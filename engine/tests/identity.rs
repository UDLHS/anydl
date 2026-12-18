//! Resume must only continue the same resource. Every case starts from a
//! half-finished partial file and checks the real output bytes against an
//! independently computed SHA-256.
mod common;

use anydl::{
    engine::*,
    meta::{Meta, Seg},
    probe,
};
use common::{pattern, ranged_with, serve, sha256, Resp};
use indicatif::ProgressBar;
use std::fs;

const N: usize = 2 << 20;
const NOW: u64 = 9; // what the server has now
const OLD: u64 = 8; // a different file of the same size

#[derive(Clone, Copy)]
enum Validator {
    Strong,
    Weak,
    LastModified,
}

struct Case {
    /// Where `/dl` redirects now (path and query).
    now_final: &'static str,
    validator: Validator,
    /// The final URL recorded in the sidecar.
    saved_final: &'static str,
    /// Content of the saved half: the same file (NOW) or another (OLD).
    saved_seed: u64,
    saved_owner: Option<&'static str>,
    owner: Option<&'static str>,
    tweak: fn(&mut Meta, &mut Vec<u8>),
}

impl Default for Case {
    fn default() -> Case {
        Case {
            now_final: "/blob?sig=2",
            validator: Validator::Strong,
            saved_final: "/blob?sig=2",
            saved_seed: NOW,
            saved_owner: None,
            owner: None,
            tweak: |_, _| {},
        }
    }
}

struct Result {
    output: Vec<u8>,
    downloaded: u64,
    old_part_after: Option<Vec<u8>>,
    error: Option<String>,
}

async fn resume(case: Case) -> Result {
    let data = pattern(NOW, N);
    let validator = case.validator;
    let now_final = case.now_final;
    let server = serve(move |req| match req.path() {
        "/dl" => Resp::redirect(now_final),
        _ => match validator {
            Validator::Strong => ranged_with(req, &data, &[("ETag", "\"v1\"")], "\"v1\""),
            Validator::Weak => ranged_with(req, &data, &[("ETag", "W/\"v1\"")], "W/\"v1\""),
            Validator::LastModified => {
                let lm = "Sun, 06 Nov 1994 08:49:37 GMT";
                ranged_with(
                    req,
                    &data,
                    &[
                        ("Last-Modified", lm),
                        ("Date", "Mon, 07 Nov 1994 08:49:37 GMT"),
                    ],
                    lm,
                )
            }
        },
    });
    let dir = tempfile::tempdir().unwrap();
    let client = make_client("test", None).unwrap();
    let info = probe::probe(&client, &server.url("/dl")).await.unwrap();

    // A partial whose first half is done.
    let mut part = pattern(case.saved_seed, N);
    part[N / 2..].fill(0);
    let mut seg = Seg::new(0, N as u64);
    seg.pos = N as u64 / 2;
    let mut meta = Meta {
        url: server.url(case.saved_final),
        origin: Some(server.url("/dl")),
        sha256: None,
        owner: case.saved_owner.map(String::from),
        total: N as u64,
        etag: info.etag.clone(),
        last_modified: info.last_modified.clone(),
        segs: vec![seg],
    };
    (case.tweak)(&mut meta, &mut part);
    let part_path = dir.path().join("file.bin.anydl-part");
    fs::write(&part_path, &part).unwrap();
    meta.save(&dir.path().join("file.bin.anydl")).unwrap();

    let opts = Options {
        mirrors: false,
        multi_ip: false,
        adaptive: false,
        min_piece: 65536,
        owner: case.owner.map(String::from),
        user_agent: "test".into(),
        ..Default::default()
    };
    let r = download(
        &client,
        &info,
        dir.path(),
        Some("file.bin"),
        &opts,
        &Global::new(8, None),
        &ProgressBar::hidden(),
    )
    .await;
    let old_part_after = fs::read(&part_path).ok();
    match r {
        Ok(out) => Result {
            output: fs::read(&out.path).unwrap(),
            downloaded: out.bytes,
            old_part_after,
            error: None,
        },
        Err(e) => Result {
            output: vec![],
            downloaded: 0,
            old_part_after,
            error: Some(format!("{e:#}")),
        },
    }
}

fn intact(r: &Result) {
    assert!(r.error.is_none(), "{:?}", r.error);
    assert_eq!(
        sha256(&r.output),
        sha256(&pattern(NOW, N)),
        "output differs from the server's file"
    );
}

/// Restarted from zero, and the old partial was left alone.
fn restarted(r: &Result, old: &[u8]) {
    intact(r);
    assert_eq!(r.downloaded, N as u64, "old bytes were reused");
    assert_eq!(
        r.old_part_after.as_deref(),
        Some(old),
        "the old partial file was modified"
    );
}

fn old_part(seed: u64) -> Vec<u8> {
    let mut p = pattern(seed, N);
    p[N / 2..].fill(0);
    p
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn same_link_signature_refresh_resumes() {
    let r = resume(Case {
        saved_final: "/blob?sig=1",
        ..Default::default()
    })
    .await;
    intact(&r);
    assert_eq!(
        r.downloaded,
        N as u64 / 2,
        "a genuine signed-link refresh should resume"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn same_link_now_another_resource_with_same_etag_restarts() {
    // The permanent link used to lead to /a, now to /blob: same size and ETag,
    // different bytes. Nothing from /a may be mixed in.
    let r = resume(Case {
        saved_final: "/a?sig=1",
        saved_seed: OLD,
        ..Default::default()
    })
    .await;
    restarted(&r, &old_part(OLD));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn other_query_parameter_is_another_resource() {
    let r = resume(Case {
        now_final: "/blob?id=2&sig=2",
        saved_final: "/blob?id=1&sig=1",
        saved_seed: OLD,
        ..Default::default()
    })
    .await;
    restarted(&r, &old_part(OLD));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn last_modified_alone_does_not_bridge_signed_links() {
    let r = resume(Case {
        validator: Validator::LastModified,
        now_final: "/blob?sig=2",
        saved_final: "/blob?sig=1",
        saved_seed: OLD,
        ..Default::default()
    })
    .await;
    restarted(&r, &old_part(OLD));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn last_modified_same_url_resumes() {
    let r = resume(Case {
        validator: Validator::LastModified,
        ..Default::default()
    })
    .await;
    intact(&r);
    assert_eq!(r.downloaded, N as u64 / 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn weak_etag_never_resumes() {
    let r = resume(Case {
        validator: Validator::Weak,
        saved_seed: OLD,
        ..Default::default()
    })
    .await;
    restarted(&r, &old_part(OLD));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stale_sidecar_with_another_etag_restarts() {
    let r = resume(Case {
        saved_seed: OLD,
        tweak: |m, _| m.etag = Some("\"v0\"".into()),
        ..Default::default()
    })
    .await;
    restarted(&r, &old_part(OLD));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn partial_with_unexpected_length_restarts() {
    let r = resume(Case {
        tweak: |_, p| p.truncate(N - 1),
        ..Default::default()
    })
    .await;
    intact(&r);
    assert_eq!(r.downloaded, N as u64);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn overlapping_segments_restart() {
    let r = resume(Case {
        tweak: |m, _| {
            let mut a = Seg::new(0, N as u64 / 2 + 10);
            a.pos = a.end;
            m.segs = vec![a, Seg::new(N as u64 / 2, N as u64)];
        },
        ..Default::default()
    })
    .await;
    intact(&r);
    assert_eq!(r.downloaded, N as u64);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_jobs_partial_is_not_reused() {
    let r = resume(Case {
        saved_owner: Some("job-a"),
        owner: Some("job-b"),
        ..Default::default()
    })
    .await;
    restarted(&r, &old_part(NOW));
    let mine = resume(Case {
        saved_owner: Some("job-a"),
        owner: Some("job-a"),
        ..Default::default()
    })
    .await;
    intact(&mine);
    assert_eq!(mine.downloaded, N as u64 / 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn checksum_mismatch_is_never_published() {
    // The site published a checksum (kept in the sidecar), and the saved half
    // is corrupt: the finished file must fail verification and be withheld.
    let r = resume(Case {
        tweak: |m, p| {
            m.sha256 = Some(sha256(&pattern(NOW, N)));
            p[100] ^= 0xff;
        },
        ..Default::default()
    })
    .await;
    assert!(
        r.error.as_deref().is_some_and(|e| e.contains("SHA-256")),
        "{:?}",
        r.error
    );
    assert!(r.output.is_empty());
}
