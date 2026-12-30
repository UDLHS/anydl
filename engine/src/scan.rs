//! Last resort for "any link": read the page ourselves and pick out the files
//! it links to or embeds (videos, audio, installers, archives, documents,
//! and the page's main image).

use anyhow::{Context, Result};
use reqwest::Client;
use url::Url;

const MEDIA: [&str; 12] = ["mp4", "webm", "mkv", "mov", "avi", "m4v", "mp3", "m4a", "flac", "wav", "ogg", "opus"];
const SOFTWARE: [&str; 14] =
    ["exe", "msi", "msix", "appx", "zip", "7z", "rar", "iso", "dmg", "pkg", "apk", "deb", "rpm", "tgz"];
const DOCS: [&str; 6] = ["pdf", "epub", "docx", "xlsx", "pptx", "torrent"];
const IMAGES: [&str; 6] = ["jpg", "jpeg", "png", "webp", "gif", "avif"];

#[derive(Debug, PartialEq, Eq, Clone, Copy, PartialOrd, Ord)]
pub enum Class {
    Media,
    Software,
    Doc,
    Image,
}

pub(crate) fn ext_of(u: &Url) -> String {
    let path = u.path().to_ascii_lowercase();
    if path.ends_with(".tar.gz") || path.ends_with(".tar.xz") || path.ends_with(".tar.zst") {
        return "tgz".into();
    }
    path.rsplit('/').next().and_then(|f| f.rsplit_once('.')).map(|(_, e)| e.to_string()).unwrap_or_default()
}

fn classify(u: &Url) -> Option<Class> {
    let e = ext_of(u);
    let e = e.as_str();
    if MEDIA.contains(&e) {
        Some(Class::Media)
    } else if SOFTWARE.contains(&e) {
        Some(Class::Software)
    } else if DOCS.contains(&e) {
        Some(Class::Doc)
    } else if IMAGES.contains(&e) {
        Some(Class::Image)
    } else {
        None
    }
}

/// Every URL-looking value in the HTML: attribute values (href, src,
/// content, data-*...) and absolute URLs inside scripts/JSON.
pub(crate) fn candidates(html: &str) -> Vec<String> {
    let html = html.replace("\\/", "/").replace("&amp;", "&");
    let mut out = Vec::new();
    let bytes = html.as_bytes();
    let mut i = 0;
    while let Some(off) = html[i..].find('=') {
        let eq = i + off;
        i = eq + 1;
        let mut j = eq + 1;
        while j < bytes.len() && bytes[j] == b' ' {
            j += 1;
        }
        let Some(&q) = bytes.get(j) else { break };
        if q != b'"' && q != b'\'' {
            continue;
        }
        if let Some(end) = html[j + 1..].find(q as char) {
            let v = &html[j + 1..j + 1 + end];
            if v.len() < 2048 && !v.contains('<') {
                out.push(v.trim().to_string());
            }
        }
    }
    out.extend(crate::resolve::extract_links(&html));
    out
}

/// The page's own preview image (og:image / twitter:image), if any.
fn og_image(html: &str, base: &Url) -> Option<Url> {
    for key in ["og:image", "twitter:image"] {
        let mut from = 0;
        while let Some(p) = html[from..].find(key) {
            let at = from + p;
            from = at + key.len();
            let tag_start = html[..at].rfind('<')?;
            let tag_end = at + html[at..].find('>')?;
            let tag = &html[tag_start..tag_end];
            if let Some(c) = tag.find("content=") {
                let rest = &tag[c + 8..];
                let q = rest.chars().next()?;
                if let Some(v) = rest[q.len_utf8()..].split(q).next() {
                    if let Ok(u) = base.join(&v.replace("&amp;", "&")) {
                        return Some(u);
                    }
                }
            }
        }
    }
    None
}

pub struct Found {
    pub url: String,
    pub class: Class,
}

pub fn find_files(html: &str, base: &Url) -> Vec<Found> {
    let mut seen = std::collections::HashSet::new();
    let mut found: Vec<Found> = candidates(html)
        .into_iter()
        .filter_map(|c| base.join(&c).ok())
        .filter(|u| matches!(u.scheme(), "http" | "https"))
        .filter_map(|u| classify(&u).map(|class| (u, class)))
        .filter(|(_, class)| *class != Class::Image) // page images are mostly icons
        .filter(|(u, _)| seen.insert(u.as_str().to_string()))
        .map(|(u, class)| Found { url: u.to_string(), class })
        .collect();
    if found.is_empty() {
        if let Some(img) = og_image(html, base) {
            found.push(Found { url: img.to_string(), class: Class::Image });
        }
    }
    found.sort_by_key(|f| f.class);
    found
}

pub async fn scan(client: &Client, page: &str) -> Result<Vec<Found>> {
    Ok(scan_page(client, page).await?.0)
}

/// The files on a page, and the page's own title.
pub async fn scan_page(client: &Client, page: &str) -> Result<(Vec<Found>, Option<String>)> {
    let resp = client.get(page).send().await.context("couldn't open the page")?;
    let base = resp.url().clone();
    let html = crate::safety::read_text(resp, crate::safety::MOST_PAGE).await.context("couldn't read the page")?;
    Ok((find_files(&html, &base), page_title(&html)))
}

/// The text of the page's <title>, as a browser shows it in the tab.
pub fn page_title(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let open = lower.find("<title")?;
    let start = open + lower[open..].find('>')? + 1;
    let end = start + lower[start..].find("</title")?;
    let text = html[start..end]
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#039;", "'")
        .replace("&nbsp;", " ");
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

/// A link that names a file (setup.exe, x.pdf) but opened a web page: a
/// download landing page. Find the link to the same file on it.
pub async fn same_file(
    client: &Client,
    page: &str,
    headers: &reqwest::header::HeaderMap,
    creds: &crate::auth::Credentials,
    user_agent: &str,
) -> Option<(crate::probe::ProbeInfo, Option<reqwest::Response>)> {
    let page = Url::parse(page).ok()?;
    let want = crate::probe::filename_from_url(&page).filter(|n| n.contains('.'))?;
    for f in scan(client, page.as_str()).await.ok()? {
        let Ok(link) = Url::parse(&f.url) else { continue };
        if link == page || crate::probe::filename_from_url(&link).as_deref() != Some(&want) {
            continue;
        }
        if let Ok((info, opened)) = crate::probe::open(client, &f.url, headers, creds, user_agent).await {
            if !crate::probe::is_html_type(info.content_type.as_deref()) {
                return Some((info, opened));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_page_title() {
        assert_eq!(page_title("<html><HEAD><Title lang=en>\n  Log in to the site | Example&amp;(Uni)\n</title>").as_deref(), Some("Log in to the site | Example&(Uni)"));
        assert_eq!(page_title("<title></title>"), None);
        assert_eq!(page_title("<p>no title</p>"), None);
    }

    #[test]
    fn finds_files_on_a_page() {
        let html = r#"<html><head><meta property="og:image" content="/cover.jpg">
            <link rel="icon" href="/favicon.png"></head><body>
            <a href="/files/setup-1.2.exe">Download</a>
            <a href='https://cdn.x.com/app.tar.gz?sig=1'>Linux</a>
            <video><source src="clip.mp4" type="video/mp4"></video>
            <a href="/about">About</a> <img src="logo.png">
            <script>var d={"file":"https:\/\/cdn.x.com\/manual.pdf"};</script></body></html>"#;
        let base = Url::parse("https://example.com/dl/page.html").unwrap();
        let f: Vec<String> = find_files(html, &base).into_iter().map(|f| f.url).collect();
        assert_eq!(
            f,
            [
                "https://example.com/dl/clip.mp4",
                "https://example.com/files/setup-1.2.exe",
                "https://cdn.x.com/app.tar.gz?sig=1",
                "https://cdn.x.com/manual.pdf",
            ]
        );
    }

    #[test]
    fn falls_back_to_preview_image() {
        let html = r#"<meta property="og:image" content="https://i.example.com/photo.jpg?w=1200&amp;q=9"><img src="a.png">"#;
        let base = Url::parse("https://example.com/post/1").unwrap();
        let f = find_files(html, &base);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].url, "https://i.example.com/photo.jpg?w=1200&q=9");
        // Not a quote, and longer than one byte.
        find_files("<meta property=og:image content=\u{201d}x.jpg\u{201d}>", &base);
    }
}
