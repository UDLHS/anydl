use anydl::{
    engine::*,
    meta::{Meta, Seg},
    probe,
};
use indicatif::ProgressBar;
use std::fs;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
const N: usize = 2 * 1024 * 1024;

#[tokio::test]
async fn rejected_range_retries_once_with_the_same_session() {
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/pluginfile.php/lecture.pdf",server.local_addr().unwrap());
    let responder = tokio::spawn(async move {
        for probe in [true,false] {
            let (mut s,_) = server.accept().await.unwrap();
            let mut buf = [0;8192];
            let n = s.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
            assert!(req.contains("cookie: session=test") && req.contains("user-agent: browser/1"));
            assert_eq!(req.contains("range: bytes=0-0"),probe);
            let reply = if probe {
                "407 Denied\r\nContent-Length: 0\r\n\r\n"
            } else {
                "200 OK\r\nContent-Length: 5\r\n\r\n%PDF-"
            };
            s.write_all(format!("HTTP/1.1 {reply}").as_bytes()).await.unwrap();
        }
    });
    let ua = "Browser/1";
    let creds = anydl::auth::Credentials::from_netscape("127.0.0.1\tFALSE\t/\tFALSE\t0\tsession\ttest\n");
    let client = make_client(ua,None).unwrap();
    let (info,body) = probe::open(&client,&url,&Default::default(),&creds,ua).await.unwrap();
    responder.await.unwrap();
    assert!(!info.ranges && info.response.contains("407 · GET → HTTP 200"));
    assert_eq!(body.unwrap().bytes().await.unwrap().as_ref(),b"%PDF-");
}

#[tokio::test]
async fn proxy_challenge_is_not_a_site_login_or_a_retry_loop() {
    for proxy in [true,false] {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/lecture.pdf",server.local_addr().unwrap());
        let responder = tokio::spawn(async move {
            for _ in 0..if proxy {1} else {2} {
                let (mut s,_) = server.accept().await.unwrap();
                s.read(&mut [0;4096]).await.unwrap();
                let challenge = if proxy {"Proxy-Authenticate: Basic\r\n"} else {""};
                s.write_all(format!("HTTP/1.1 407 Denied\r\n{challenge}Connection: close\r\nContent-Length: 0\r\n\r\n").as_bytes()).await.unwrap();
            }
        });
        let err = probe::probe(&make_client("test",None).unwrap(),&url).await.unwrap_err().to_string();
        assert!(err.contains("407") && !err.contains("log in"));
        assert_eq!(err.contains("proxy"),proxy);
        responder.await.unwrap();
    }
}

/// Position-dependent content: a byte written at the wrong offset is detected.
fn pattern(from: usize, len: usize) -> Vec<u8> {
    (from..from + len).map(|i| ((i * 7 + i / 251) % 251) as u8).collect()
}

async fn server(tag: bool) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/new/sample.zip", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0; 8192];
                let mut len = 0;
                while !buf[..len].ends_with(b"\r\n\r\n") {
                    let Ok(n) = s.read(&mut buf[len..]).await else { return };
                    if n == 0 {
                        return;
                    }
                    len += n;
                }
                let req = String::from_utf8_lossy(&buf[..len]).to_lowercase();
                let range = req.lines().find_map(|l| l.strip_prefix("range: bytes="));
                let (status, span, bytes, from) = if let Some(v) = range {
                    let (a, b) = v.split_once('-').unwrap();
                    let from = a.parse::<usize>().unwrap();
                    let size = b.parse::<usize>().unwrap() - from + 1;
                    if size > 1 && (!tag || !req.contains("if-range: \"v1\"")) {
                        return;
                    }
                    ("206 Partial Content", format!("Content-Range: bytes {v}/{N}\r\n"), size, from)
                } else {
                    ("200 OK", String::new(), N, 0)
                };
                let ver = if tag { "ETag: \"v1\"\r\n" } else { "" };
                // Faults appear only after the successful 0-0 probe.
                let (status, span, ver) = match req.split_whitespace().nth(1).unwrap_or("") {
                    "/changed" if bytes > 1 => (status, span, "ETag: \"v2\"\r\n"),
                    "/wrong-total" if bytes > 1 => (status, span.replace(&N.to_string(), "9999999"), ver),
                    "/no-range" if bytes > 1 => (status, String::new(), ver),
                    "/ignored" if bytes > 1 => ("200 OK", String::new(), ver),
                    "/unsatisfiable" if bytes > 1 => ("416 Range Not Satisfiable", String::new(), ver),
                    _ => (status,span,ver),
                };
                let head = format!("HTTP/1.1 {status}\r\n{ver}{span}Content-Length: {bytes}\r\nConnection: close\r\n\r\n");
                let _ = s.write_all(head.as_bytes()).await;
                let _ = s.write_all(&pattern(from, bytes)).await;
            });
        }
    });
    url
}

async fn transfer(tag: bool, same: bool, corrupt: bool) {
    transfer_from(tag, same, corrupt, None).await
}

/// `signed`: a query the sidecar's final URL had, which today's lacks
/// (signed CDN links change while the origin link stays the same).
async fn transfer_from(tag: bool, same: bool, corrupt: bool, signed: Option<&str>) {
    let dir = tempfile::tempdir().unwrap();
    let url = server(tag).await;
    let client = make_client("test", None).unwrap();
    let info = probe::probe(&client, &url).await.unwrap();
    assert!(info.response.contains("HTTP 206"));
    assert!(info.response.contains(&format!("Content-Range: bytes 0-0/{N}")));
    assert_eq!(info.resume_reason(), if tag { "Yes" } else { "Ranges available, but no strong file validator" });
    let base = dir.path();
    let part = base.join("sample.zip.anydl-part");
    let mut old = vec![65; N];
    if same && tag && !corrupt {
        old[..N / 2].copy_from_slice(&pattern(0, N / 2))
    }
    fs::write(&part, &old).unwrap();
    let mut seg = Seg::new(0, N as u64);
    seg.pos = if corrupt { N as u64 + 1 } else { N as u64 / 2 };
    Meta {
        url: match signed {
            Some(q) => format!("{url}{q}"),
            None if same => url.clone(),
            None => url.replace("/new/", "/old/"),
        },
        origin: signed.map(|_| url.clone()),
        owner: None,
        sha256: None,
        total: N as u64,
        etag: info.etag.clone(),
        last_modified: None,
        segs: vec![seg],
    }
    .save(&base.join("sample.zip.anydl"))
    .unwrap();
    let opts = Options { mirrors: false, multi_ip: false, adaptive: false, min_piece: 65536, ..Default::default() };
    let out = download(&client, &info, base, None, &opts, &Global::new(8, None), &ProgressBar::hidden()).await.unwrap();
    assert!(fs::read(&out.path).unwrap() == pattern(0, N));
    if tag && same && !corrupt {
        assert_eq!(out.bytes, N as u64 / 2);
    } else {
        assert_eq!(out.bytes, N as u64);
        assert!(fs::read(part).unwrap() == old);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unrelated_partial_without_validators() {
    transfer(false, false, false).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn matching_strong_validator() {
    transfer(true, true, false).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn same_tag_unrelated_url() {
    transfer(true, false, false).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn invalid_metadata() {
    transfer(true, true, true).await
}

/// Signed CDN links (GitHub, S3) change after they expire. The same origin
/// link with the same strong ETag is still the same file, so it resumes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn refreshed_signed_url_resumes() {
    transfer_from(true, true, false, Some("?sig=expired")).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_same_name() {
    let dir = tempfile::tempdir().unwrap();
    let url = server(true).await;
    let client = make_client("test", None).unwrap();
    let info = probe::probe(&client, &url).await.unwrap();
    let opts = Options { mirrors: false, multi_ip: false, adaptive: false, min_piece: 65536, ..Default::default() };
    let global = Global::new(16, None);
    let pb = ProgressBar::hidden();
    let run = || download(&client, &info, dir.path(), None, &opts, &global, &pb);
    let (a, b) = tokio::join!(run(), run());
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_ne!(a.path, b.path);
    for file in [a, b] {
        assert!(fs::read(file.path).unwrap() == pattern(0, N));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_transfer_can_resume() {
    use std::sync::{atomic::Ordering::SeqCst, Arc};
    let dir = tempfile::tempdir().unwrap();
    let url = server(true).await;
    let client = make_client("test", None).unwrap();
    let info = probe::probe(&client, &url).await.unwrap();
    let live = Arc::new(Live::default());
    let opts = Options {
        live: Some(live.clone()),
        mirrors: false,
        multi_ip: false,
        adaptive: false,
        min_piece: 65536,
        ..Default::default()
    };
    let pb = ProgressBar::hidden();
    let limited = Global::new(2, Some(512 * 1024));
    let pause = async {
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        live.cancel.store(true, SeqCst);
    };
    let (r, _) = tokio::join!(download(&client, &info, dir.path(), None, &opts, &limited, &pb), pause);
    assert!(is_paused(&r.err().unwrap()));
    live.cancel.store(false, SeqCst);
    let out = download(&client, &info, dir.path(), None, &opts, &Global::new(8, None), &pb).await.unwrap();
    assert_eq!(out.path, dir.path().join("sample.zip"));
    assert!(fs::read(out.path).unwrap() == pattern(0, N));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn malformed_or_changed_ranges_are_never_published() {
    let client = make_client("test", None).unwrap();
    let base = server(true).await;
    let opts = Options { mirrors: false, multi_ip: false, adaptive: false, ..Default::default() };
    for fault in ["changed", "wrong-total", "no-range", "ignored", "unsatisfiable"] {
        let dir = tempfile::tempdir().unwrap();
        let url = base.replace("new/sample.zip", fault);
        let info = probe::probe(&client, &url).await.unwrap();
        assert!(info.ranges);
        let global = Global::new(2, None);
        let pb = ProgressBar::hidden();
        let run = download(&client, &info, dir.path(), Some("test.bin"), &opts, &global, &pb);
        let result = tokio::time::timeout(std::time::Duration::from_secs(8), run).await.unwrap();
        assert!(result.is_err(), "{fault}");
        assert!(!dir.path().join("test.bin").exists());
    }
}

/// A server that ignores ranges (many download.php scripts, often far away)
/// is asked once: the download reads the answer the probe already got. The
/// size stays unknown when the server doesn't give it.
#[tokio::test(flavor = "multi_thread")]
async fn whole_file_answers_are_not_requested_twice() {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/download.php?file=a.zip", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0; 8192];
                let _ = s.read(&mut buf).await;
                ASKED.fetch_add(1, SeqCst);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nConnection: close\r\n\r\n").await;
                for i in 0..6 {
                    let _ = s.write_all(&pattern(i * 100_000, 100_000)).await;
                    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                }
            });
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let ua = "test";
    let client = anydl::engine::make_client(ua, None).unwrap();
    let (info, opened) =
        anydl::probe::open(&client, &url, &Default::default(), &Default::default(), ua).await.unwrap();
    assert!(info.total.is_none() && !info.ranges && opened.is_some());
    assert!(info.response.contains("HTTP 200 · Content-Length: absent · Content-Range: absent"));
    assert_eq!(info.resume_reason(), "No usable byte range returned");
    let live = std::sync::Arc::new(anydl::engine::Live::default());
    let opts = anydl::engine::Options { live: Some(live.clone()), ..Default::default() };
    let global = anydl::engine::Global::new(4, None);
    let pb = indicatif::ProgressBar::hidden();
    let job = anydl::engine::download_opened(&client, &info, opened, dir.path(), Some("a.zip"), &opts, &global, &pb);
    tokio::pin!(job);
    live.hold.store(true, SeqCst);
    // The original stream stays open, even when bytes arrive during pause.
    assert!(tokio::time::timeout(std::time::Duration::from_millis(325), &mut job).await.is_err());
    assert_eq!(live.done.load(SeqCst), 0);
    live.hold.store(false, SeqCst);
    let mut early = false;
    let out = loop {
        tokio::select! {
            r = &mut job => break r.unwrap(),
            _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {
                let segs = live.segs.lock().unwrap().clone();
                early |= segs.first().is_some_and(|s| s[2] > 0 && s[1] == 0);
            }
        }
    };
    assert!(early, "progress shows before the first megabyte, and not as finished");
    assert_eq!(std::fs::read(out.path).unwrap(), pattern(0, 600_000));
    assert_eq!(ASKED.load(SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancel_during_held_stream_never_publishes_or_leaves_a_partial() {
    use std::{sync::{atomic::Ordering::SeqCst, Arc}, time::Duration};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/held.bin", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let (mut s, _) = listener.accept().await.unwrap();
        let mut buf = [0; 4096];
        let _ = s.read(&mut buf).await;
        s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5000000\r\n\r\nfirst").await.unwrap();
        tokio::time::sleep(Duration::from_secs(5)).await;
    });
    let client = make_client("test", None).unwrap();
    let (info, opened) = probe::open(&client, &url, &Default::default(), &Default::default(), "test").await.unwrap();
    let live = Arc::new(Live::default());
    live.hold.store(true, SeqCst);
    let opts = Options { live: Some(live.clone()), ..Default::default() };
    let dir = tempfile::tempdir().unwrap();
    let global = Global::new(1, None);
    let pb = ProgressBar::hidden();
    let transfer = download_opened(&client, &info, opened, dir.path(), None, &opts, &global, &pb);
    let cancel = async {
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert!(dir.path().join("held.bin.anydl-part").exists());
        live.cancel.store(true, SeqCst);
    };
    let (result, _) = tokio::join!(tokio::time::timeout(Duration::from_secs(3), transfer), cancel);
    assert!(is_paused(&result.unwrap().err().unwrap()));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}
