//! Files a server labels as web pages (Moodle does this to .ipynb).

mod common;

use anydl::{auth::Credentials, engine::*, resolve};
use common::{serve, Req, Resp};
use indicatif::ProgressBar;

fn notebook() -> Vec<u8> {
    let cell = r#"{"cell_type":"code","outputs":[{"data":{"text/html":["<html><table></table>"]}}]}"#;
    format!("{{ \"nbformat\": 4, \"cells\": [{}] }}", vec![cell; 400].join(",")).into_bytes()
}

const LOGIN: &[u8] = b"<!DOCTYPE html><html><title>Log in to the site</title></html>";

fn moodle(ranges: bool) -> impl Fn(&Req) -> Resp {
    move |req| {
        let html = |status, body: &[u8]| {
            let mut r = Resp::new(status).header("Content-Type", "text/html; charset=utf-8");
            r.body = body.to_vec();
            r
        };
        if req.header("cookie") != Some("session=ok") {
            return html(200, LOGIN);
        }
        let file = notebook();
        match req.range() {
            None => html(200, &file),
            Some(_) if !ranges => Resp::new(407),
            Some((a, b)) => {
                let b = b.min(file.len() as u64 - 1);
                html(206, &file[a as usize..=b as usize])
                    .header("ETag", "\"v1\"")
                    .header("Content-Range", format!("bytes {a}-{b}/{}", file.len()))
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn notebook_labelled_as_a_web_page_downloads_as_a_file() {
    for ranges in [false, true] {
        let server = serve(moodle(ranges));
        let url = server.url("/pluginfile.php/1/mod_resource/content/1/Android_Malware.ipynb");
        let ua = "Browser/1";
        let client = make_client(ua, None).unwrap();
        let creds = Credentials::from_netscape("127.0.0.1\tFALSE\t/\tFALSE\t0\tsession\tok\n");
        let kind = resolve::resolve_auth(&client, &url, &Default::default(), &creds, ua).await.unwrap();
        let resolve::Kind::Direct(info) = kind else { panic!("taken for a web page (ranges: {ranges})") };
        assert_eq!(info.filename, "Android_Malware.ipynb");
        assert_eq!(info.total, Some(notebook().len() as u64));
        assert_eq!(info.ranges, ranges);

        let dir = tempfile::tempdir().unwrap();
        let opts = Options { credentials: creds, user_agent: ua.into(), ..Default::default() };
        let out = download(&client, &info, dir.path(), None, &opts, &Global::new(8, None), &ProgressBar::hidden()).await.unwrap();
        assert_eq!(out.path.file_name().unwrap(), "Android_Malware.ipynb");
        assert_eq!(std::fs::read(out.path).unwrap(), notebook());
    }
}

#[tokio::test]
async fn login_page_under_a_file_name_is_still_a_page() {
    let server = serve(moodle(false));
    let client = make_client("Browser/1", None).unwrap();
    let kind = resolve::resolve(&client, &server.url("/pluginfile.php/1/Android_Malware.ipynb")).await.unwrap();
    assert!(matches!(kind, resolve::Kind::Page(_)));
}
