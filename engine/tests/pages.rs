//! Links that name a file but open a download page.

mod common;

use anydl::{engine::make_client, scan};
use common::{serve, Resp};

fn html(body: &str) -> Resp {
    let mut r = Resp::new(200).header("Content-Type", "text/html");
    r.body = body.as_bytes().to_vec();
    r
}

#[tokio::test]
async fn landing_page_leads_to_the_same_file_only() {
    let server = serve(|req| match req.path() {
        "/get/book.pdf" => html(r#"<html><a href="/ads/other.pdf">x</a><a href="/get/book.pdf">x</a><a href="/files/book.pdf?k=1">x</a></html>"#),
        "/login/book.pdf" => html(r#"<html><a href="/ads/other.pdf">x</a><a href="/get/book.pdf">x</a></html>"#),
        "/files/book.pdf" => {
            let mut r = Resp::new(200).header("Content-Type", "application/pdf");
            r.body = b"%PDF-1.7".to_vec();
            r
        }
        _ => Resp::new(404),
    });
    let ua = "Browser/1";
    let client = make_client(ua, None).unwrap();
    let find = |path: &str| {
        let (client, url) = (client.clone(), server.url(path));
        async move { scan::same_file(&client, &url, &Default::default(), &Default::default(), ua).await }
    };
    let (info, body) = find("/get/book.pdf").await.unwrap();
    assert_eq!(info.final_url.path(), "/files/book.pdf");
    assert_eq!(body.unwrap().bytes().await.unwrap().as_ref(), b"%PDF-1.7");
    // Another page or another file is no substitute.
    assert!(find("/login/book.pdf").await.is_none());
}
