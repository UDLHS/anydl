//! Credentials must reach only the destinations they belong to, also when an
//! expired signed link is refreshed in the middle of a download.
mod common;

use anydl::{engine::*, probe};
use common::{pattern, ranged, serve, sha256, Req, Resp};
use indicatif::ProgressBar;
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, COOKIE};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    Arc,
};

const N: usize = 6 << 20;
const ETAG: &str = "\"v1\"";

fn secret_headers() -> HeaderMap {
    let mut h = HeaderMap::new();
    h.insert(
        AUTHORIZATION,
        HeaderValue::from_static("Bearer synthetic-token"),
    );
    h.insert(COOKIE, HeaderValue::from_static("session=synthetic"));
    h
}

fn carries_secret(r: &Req) -> bool {
    r.header("authorization").is_some()
        || r.header("cookie").is_some_and(|c| c.contains("synthetic"))
}

fn opts(headers: HeaderMap, conns: usize) -> Options {
    Options {
        headers,
        max_conns: conns,
        start_conns: conns,
        adaptive: false,
        multi_ip: false,
        mirrors: false,
        min_piece: 256 << 10,
        max_chunk: 1 << 20,
        user_agent: "test".into(),
        ..Default::default()
    }
}

/// `/dl` redirects to `/blob?sig=1` on 127.0.0.1. After a few ranged
/// requests that link "expires" (403) and `/dl` redirects to `refreshed`.
struct Expiring {
    server: common::Server,
    expired: Arc<AtomicBool>,
}

fn expiring(
    data: Arc<Vec<u8>>,
    refreshed: impl Fn(u16) -> String + Send + Sync + 'static,
    served_before_expiry: usize,
) -> Expiring {
    let expired = Arc::new(AtomicBool::new(false));
    let count = Arc::new(AtomicUsize::new(0));
    let (e, c) = (expired.clone(), count.clone());
    let port = Arc::new(std::sync::OnceLock::<u16>::new());
    let p = port.clone();
    let server = serve(move |req| {
        let port = *p.get().unwrap();
        match req.path() {
            "/dl" if e.load(SeqCst) => Resp::redirect(refreshed(port)),
            "/dl" => Resp::redirect(format!("http://127.0.0.1:{port}/blob?sig=1")),
            "/blob" | "/other" => {
                let old = req.query() == "sig=1" && req.host.starts_with("127.0.0.1");
                if old && e.load(SeqCst) {
                    return Resp::new(403);
                }
                if old
                    && req.range().is_some_and(|(a, b)| b > a)
                    && c.fetch_add(1, SeqCst) + 1 >= served_before_expiry
                {
                    e.store(true, SeqCst);
                }
                ranged(req, &data, ETAG)
            }
            _ => Resp::new(404),
        }
    });
    port.set(server.port).unwrap();
    Expiring { server, expired }
}

async fn run(url: &str, o: &Options) -> anyhow::Result<(Outcome, tempfile::TempDir)> {
    let dir = tempfile::tempdir().unwrap();
    let client = make_client("test", None).unwrap();
    let info = probe::probe_with(&client, url, &o.headers).await?;
    let out = download(
        &client,
        &info,
        dir.path(),
        Some("file.bin"),
        o,
        &Global::new(16, None),
        &ProgressBar::hidden(),
    )
    .await?;
    Ok((out, dir))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn refresh_to_another_host_never_receives_credentials() {
    let data = Arc::new(pattern(1, N));
    let s = expiring(
        data.clone(),
        |port| format!("http://localhost:{port}/blob?sig=2"),
        2,
    );
    let result = run(&s.server.url("/dl"), &opts(secret_headers(), 1)).await;
    assert!(
        s.expired.load(SeqCst),
        "the link never expired; the test proves nothing"
    );
    let reqs = s.server.requests();
    let leaked: Vec<_> = reqs
        .iter()
        .filter(|r| r.host.starts_with("localhost") && carries_secret(r))
        .collect();
    assert!(
        leaked.is_empty(),
        "credentials reached another host: {leaked:?}"
    );
    // The original host did get them (legitimate same-site download).
    assert!(reqs
        .iter()
        .any(|r| r.host.starts_with("127.0.0.1") && r.path() == "/blob" && carries_secret(r)));
    // Another host is another resource: never joined to the old bytes.
    if let Ok((out, _dir)) = result {
        assert_eq!(sha256(&std::fs::read(out.path).unwrap()), sha256(&data));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn refresh_to_another_port_never_receives_credentials() {
    let data = Arc::new(pattern(2, N));
    let other = serve({
        let d = data.clone();
        move |req| ranged(req, &d, ETAG)
    });
    let other_port = other.port;
    let s = expiring(
        data.clone(),
        move |_| format!("http://127.0.0.1:{other_port}/blob?sig=2"),
        2,
    );
    let _ = run(&s.server.url("/dl"), &opts(secret_headers(), 1)).await;
    assert!(s.expired.load(SeqCst));
    let leaked: Vec<_> = other
        .requests()
        .into_iter()
        .filter(carries_secret)
        .collect();
    assert!(
        leaked.is_empty(),
        "credentials reached another port: {leaked:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn same_site_signed_refresh_keeps_credentials_and_bytes() {
    let data = Arc::new(pattern(3, N));
    let s = expiring(
        data.clone(),
        |port| format!("http://127.0.0.1:{port}/blob?sig=2"),
        2,
    );
    let (out, _dir) = run(&s.server.url("/dl"), &opts(secret_headers(), 4))
        .await
        .expect("same-site refresh should finish");
    assert!(s.expired.load(SeqCst));
    assert_eq!(sha256(&std::fs::read(&out.path).unwrap()), sha256(&data));
    let reqs = s.server.requests();
    // Every request to the refreshed link carried the credentials it is allowed.
    let fresh: Vec<_> = reqs
        .iter()
        .filter(|r| r.query() == "sig=2" && r.range().is_some_and(|(a, b)| b > a))
        .collect();
    assert!(!fresh.is_empty(), "the refreshed link was never used");
    assert!(fresh.iter().all(|r| carries_secret(r)));
}

/// The link itself worked at first, and then moves.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_link_that_moves_in_the_middle_is_followed_only_to_the_same_file() {
    let (same, other) = ("/blob?id=1&sig=2", "/blob?id=2&sig=2");
    // With credentials the engine follows redirects itself.
    for (to, fine, headers) in [(same, true, HeaderMap::new()), (same, true, secret_headers()), (other, false, HeaderMap::new())] {
        let data = Arc::new(pattern(6, N));
        // Same size and ETag, other bytes: only the link tells them apart.
        let (d, other, count) = (data.clone(), pattern(7, N), AtomicUsize::new(0));
        let server = serve(move |req| {
            if req.query() == "id=1&sig=1" {
                // Asking for the first byte still works, as at YouTube.
                if req.range().is_some_and(|(a, b)| b > a) && count.fetch_add(1, SeqCst) >= 2 {
                    return Resp::redirect(to);
                }
            }
            ranged(req, if req.query().starts_with("id=2") { &other } else { &d }, ETAG)
        });
        let dir = tempfile::tempdir().unwrap();
        let client = make_client("test", None).unwrap();
        let o = opts(headers, 1);
        let info = probe::probe_with(&client, &server.url("/blob?id=1&sig=1"), &o.headers).await.unwrap();
        let global = Global::new(4, None);
        let result = download(&client, &info, dir.path(), Some("file.bin"), &o, &global, &ProgressBar::hidden()).await;
        assert!(server.requests().iter().any(|r| r.query().ends_with("sig=2")), "the link never moved");
        assert_eq!(result.is_ok(), fine, "{to}: {:?}", result.err());
        if fine {
            assert_eq!(sha256(&std::fs::read(dir.path().join("file.bin")).unwrap()), sha256(&data));
        } else {
            assert!(!dir.path().join("file.bin").exists());
            let half = std::fs::read(dir.path().join("file.bin.anydl-part")).unwrap();
            assert!(half.iter().any(|b| *b != 0), "nothing had arrived; the test proves nothing");
            assert!(half.iter().zip(data.iter()).all(|(got, want)| *got == 0 || got == want), "bytes of another file were kept");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn refresh_to_another_path_is_not_joined() {
    let data = Arc::new(pattern(4, N));
    let s = expiring(
        data.clone(),
        |port| format!("http://127.0.0.1:{port}/other?sig=2"),
        2,
    );
    let result = run(&s.server.url("/dl"), &opts(secret_headers(), 1)).await;
    assert!(s.expired.load(SeqCst));
    let joined = s
        .server
        .requests()
        .iter()
        .any(|r| r.path() == "/other" && r.range().is_some_and(|(a, b)| b > a));
    assert!(
        !joined,
        "bytes from a different resource were requested into the same file"
    );
    assert!(
        result.is_err(),
        "a download whose link changed identity must stop (resumable), not finish"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn expired_session_stops_without_publishing() {
    let data = Arc::new(pattern(5, N));
    let expired = Arc::new(AtomicBool::new(false));
    let count = Arc::new(AtomicUsize::new(0));
    let (e, c, d) = (expired.clone(), count.clone(), data.clone());
    let server = serve(move |req| match req.path() {
        // Once the session ends the origin wants a login.
        "/dl" if e.load(SeqCst) => Resp::new(403),
        "/dl" => Resp::redirect("/blob?sig=1"),
        _ if e.load(SeqCst) => Resp::new(403),
        _ => {
            if req.range().is_some_and(|(a, b)| b > a) && c.fetch_add(1, SeqCst) + 1 >= 2 {
                e.store(true, SeqCst);
            }
            ranged(req, &d, ETAG)
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let client = make_client("test", None).unwrap();
    let o = opts(secret_headers(), 1);
    let info = probe::probe_with(&client, &server.url("/dl"), &o.headers)
        .await
        .unwrap();
    let r = download(
        &client,
        &info,
        dir.path(),
        Some("file.bin"),
        &o,
        &Global::new(4, None),
        &ProgressBar::hidden(),
    )
    .await;
    assert!(r.is_err());
    assert!(
        !dir.path().join("file.bin").exists(),
        "a partial file was published"
    );
    assert!(
        dir.path().join("file.bin.anydl").exists(),
        "progress should be kept for a later resume"
    );
}

fn cookies(lines: &[(&str, &str, &str, u64)]) -> anydl::auth::Credentials {
    // (host, path, name, expires) host-only cookies on HTTP.
    let text: String = lines
        .iter()
        .map(|(h, p, n, e)| format!("{h}\tFALSE\t{p}\tFALSE\t{e}\t{n}\tsynthetic-{n}\n"))
        .collect();
    anydl::auth::Credentials::from_netscape(&text)
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn redirect_chain_away_and_back_follows_cookie_rules() {
    let data = Arc::new(pattern(6, 1 << 20));
    let d = data.clone();
    let port = Arc::new(std::sync::OnceLock::<u16>::new());
    let p = port.clone();
    let server = serve(move |req| {
        let port = *p.get().unwrap();
        match (req.host.starts_with("localhost"), req.path()) {
            (false, "/dl") => Resp::redirect(format!("http://localhost:{port}/cdn")),
            (true, "/cdn") => Resp::redirect(format!("http://127.0.0.1:{port}/files/blob")),
            (false, "/files/blob") => ranged(req, &d, ETAG),
            _ => Resp::new(404),
        }
    });
    port.set(server.port).unwrap();
    let mut o = opts(secret_headers(), 2);
    o.headers.remove(COOKIE);
    // A site-wide cookie, and one scoped to /dl only.
    o.credentials = cookies(&[
        ("127.0.0.1", "/", "site", 0),
        ("127.0.0.1", "/dl", "dlonly", 0),
    ]);
    let client = make_client("test", None).unwrap();
    let mut plain = o.headers.clone();
    let creds = anydl::auth::Credentials::take_from(&mut plain).merge(&o.credentials);
    let info = probe::probe_auth(&client, &server.url("/dl"), &plain, &creds, "test")
        .await
        .unwrap();
    assert!(!info.kept, "the chain left the origin");
    let dir = tempfile::tempdir().unwrap();
    let out = download(
        &client,
        &info,
        dir.path(),
        Some("f.bin"),
        &o,
        &Global::new(8, None),
        &ProgressBar::hidden(),
    )
    .await
    .unwrap();
    assert_eq!(sha256(&std::fs::read(out.path).unwrap()), sha256(&data));

    for r in server.requests() {
        let cookie = r.header("cookie").unwrap_or("");
        match (r.host.starts_with("localhost"), r.path()) {
            (true, _) => assert!(
                r.header("cookie").is_none() && r.header("authorization").is_none(),
                "other host got {r:?}"
            ),
            (false, "/dl") => {
                assert!(
                    cookie.contains("site=")
                        && cookie.contains("dlonly=")
                        && r.header("authorization").is_some()
                );
            }
            (false, "/files/blob") => {
                // Back on the original host: its site cookie applies again (RFC
                // 6265), the /dl-only cookie does not, and Authorization, once
                // dropped by the chain, is never restored.
                assert!(cookie.contains("site="), "{r:?}");
                assert!(
                    !cookie.contains("dlonly="),
                    "path-scoped cookie leaked: {r:?}"
                );
                assert!(
                    r.header("authorization").is_none(),
                    "Authorization restored after the chain left: {r:?}"
                );
            }
            _ => {}
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cookie_expiring_during_a_long_download_stops_being_sent() {
    let data = Arc::new(pattern(7, 6 << 20));
    let d = data.clone();
    let server = serve(move |req| {
        ranged(req, &d, ETAG).paced(64 << 10, std::time::Duration::from_millis(60))
    });
    let mut o = opts(HeaderMap::new(), 1);
    o.max_chunk = 256 << 10;
    o.min_piece = 64 << 10;
    o.credentials = cookies(&[
        ("127.0.0.1", "/", "short", unix_now() + 2),
        ("127.0.0.1", "/", "long", 0),
    ]);
    let client = make_client("test", None).unwrap();
    let info = probe::probe_auth(
        &client,
        &server.url("/f"),
        &HeaderMap::new(),
        &o.credentials,
        "test",
    )
    .await
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let out = download(
        &client,
        &info,
        dir.path(),
        Some("f.bin"),
        &o,
        &Global::new(8, None),
        &ProgressBar::hidden(),
    )
    .await
    .unwrap();
    assert_eq!(sha256(&std::fs::read(out.path).unwrap()), sha256(&data));
    let reqs = server.requests();
    let first = reqs
        .first()
        .unwrap()
        .header("cookie")
        .unwrap_or("")
        .to_string();
    let last = reqs
        .last()
        .unwrap()
        .header("cookie")
        .unwrap_or("")
        .to_string();
    assert!(
        first.contains("short=") && first.contains("long="),
        "{first}"
    );
    assert!(
        !last.contains("short=") && last.contains("long="),
        "expired cookie still sent: {last}"
    );
}
