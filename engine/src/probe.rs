//! Probing a URL: size, range support, file name, content type.

use anyhow::{bail, Result};
use percent_encoding::percent_decode_str;
use reqwest::{
    header::{CONTENT_DISPOSITION, CONTENT_RANGE, CONTENT_TYPE, ETAG, LAST_MODIFIED, RANGE},
    Client, StatusCode,
};
use url::Url;

use crate::auth::{plain_for, same_origin, Credentials};

#[derive(Debug, Clone)]
pub struct ProbeInfo {
    /// The link as given (before redirects): asked again when the
    /// redirected link expires, and for the mirror list.
    pub origin: Url,
    pub final_url: Url,
    pub total: Option<u64>,
    pub ranges: bool,
    pub filename: String,
    pub content_type: Option<String>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub date: Option<String>,
    /// The redirect chain never left the origin, so bound credentials
    /// (Authorization, raw Cookie) may go to `final_url`.
    pub kept: bool,
    /// Safe to show in the desktop UI. Never retain cookies or redirect URLs here.
    pub response: String,
}

impl ProbeInfo {
    pub fn resume_reason(&self) -> &'static str {
        if self.total == Some(0) {
            "Empty file"
        } else if !self.ranges {
            "No usable byte range returned"
        } else if self.validator().is_none() {
            "Ranges available, but no strong file validator"
        } else {
            "Yes"
        }
    }

    /// Only strong validators can safely join separate HTTP responses.
    pub fn validator(&self) -> Option<&str> {
        if let Some(tag) = self.etag.as_deref() {
            return (tag.len() >= 2
                && tag.starts_with('"')
                && tag.ends_with('"')
                && tag[1..tag.len() - 1].bytes().all(|b| b > 32 && b != b'"' && b != 127))
            .then_some(tag);
        }
        let modified = self.last_modified.as_deref()?;
        let date = httpdate::parse_http_date(self.date.as_deref()?).ok()?;
        let age = date.duration_since(httpdate::parse_http_date(modified).ok()?).ok()?;
        (age.as_secs() >= 60).then_some(modified)
    }
}

pub fn exact_range(value: &str) -> Option<(u64, u64, u64)> {
    let (unit, range) = value.trim().split_once(' ')?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (span, total) = range.split_once('/')?;
    let (start, end) = span.split_once('-')?;
    let (a, b, n) = (start.parse().ok()?, end.parse().ok()?, total.parse().ok()?);
    (a <= b && b < n).then_some((a, b, n))
}

pub fn identity(h: &reqwest::header::HeaderMap) -> bool {
    h.get_all(reqwest::header::CONTENT_ENCODING).iter().all(|v| v.as_bytes().eq_ignore_ascii_case(b"identity"))
}

/// Ask for the first byte only. A `206` with a full `Content-Range` means the
/// server supports ranged (multi-connection) downloads.
pub async fn probe(client: &Client, url: &str) -> Result<ProbeInfo> {
    probe_with(client, url, &Default::default()).await
}

/// Same as [`probe`], sending extra headers (Referer, Cookie, ...). Cookie
/// and Authorization headers are bound to the link's own origin.
pub async fn probe_with(client: &Client, url: &str, headers: &reqwest::header::HeaderMap) -> Result<ProbeInfo> {
    let mut plain = headers.clone();
    let creds = Credentials::take_from(&mut plain);
    probe_auth(client, url, &plain, &creds, "").await
}

/// Probe with credentials. Private requests follow redirects by hand: the
/// cookie store picks cookies for each hop, and bound headers are dropped for
/// good once the chain leaves the origin.
pub async fn probe_auth(
    client: &Client,
    url: &str,
    headers: &reqwest::header::HeaderMap,
    creds: &Credentials,
    user_agent: &str,
) -> Result<ProbeInfo> {
    Ok(open(client, url, headers, creds, user_agent).await?.0)
}

/// The answer's head must come in time; its body may take as long as it needs.
async fn send(request: reqwest::RequestBuilder) -> Result<reqwest::Response> {
    tokio::time::timeout(std::time::Duration::from_secs(30), request.send())
        .await
        .map_err(|_| anyhow::anyhow!("the server didn't answer within 30 seconds"))?
        .map_err(|e| reqwest::Error::without_url(e).into())
}

/// Like [`probe_auth`]. A server that can't send parts of a file answers with
/// the whole file: that response is returned too, so a download can read it
/// instead of connecting and asking a second time.
pub async fn open(
    client: &Client,
    url: &str,
    headers: &reqwest::header::HeaderMap,
    creds: &Credentials,
    user_agent: &str,
) -> Result<(ProbeInfo, Option<reqwest::Response>)> {
    let origin = crate::resolve::raw_link(Url::parse(url)?);
    let private = creds.is_private();
    let mut kept = true;
    // Some file servers reject the one-byte probe with 407 even though a
    // normal GET works. Retry once, keeping the same client and redirect rules.
    let mut full_get = false;
    let (resp, asker) = if private {
        let mut b = Client::builder().redirect(reqwest::redirect::Policy::none()).connect_timeout(std::time::Duration::from_secs(15));
        if !user_agent.is_empty() {
            b = b.user_agent(user_agent);
        }
        let scoped = crate::auth::with_cookies(b, creds).build()?;
        let mut target = origin.clone();
        let mut hops = 0;
        let resp = loop {
            let request = scoped
                .get(target.clone())
                .headers(plain_for(headers, &target))
                .headers(creds.bound_for(&origin, &target, kept))
                .header("Accept-Encoding", "identity");
            let resp = send(if full_get { request } else { request.header(RANGE, "bytes=0-0") }).await?;
            if !full_get && retry_without_range(&resp) {
                full_get = true;
                continue;
            }
            if !resp.status().is_redirection() {
                break resp;
            }
            hops += 1;
            anyhow::ensure!(hops <= 10, "too many redirects");
            let location = resp.headers().get("location").ok_or_else(|| anyhow::anyhow!("missing redirect target"))?.to_str()?;
            let next = resp.url().join(location)?;
            anyhow::ensure!(matches!(next.scheme(), "http" | "https"), "unsupported redirect");
            kept &= same_origin(&origin, &next);
            target = next;
        };
        (resp, scoped)
    } else {
        let request = client
            .get(origin.clone())
            .headers(plain_for(headers, &origin))
            .header("Accept-Encoding", "identity");
        let resp = send(request.try_clone().expect("GET without a body").header(RANGE, "bytes=0-0")).await?;
        let resp = if retry_without_range(&resp) {
            full_get = true;
            drop(resp);
            send(request).await?
        } else {
            resp
        };
        (resp, client.clone())
    };
    let status = resp.status();
    let empty =
        status == StatusCode::RANGE_NOT_SATISFIABLE && resp.headers().get(CONTENT_RANGE).is_some_and(|v| v == "bytes */0");
    if !status.is_success() && !empty {
        if status == StatusCode::PROXY_AUTHENTICATION_REQUIRED {
            if resp.headers().contains_key(reqwest::header::PROXY_AUTHENTICATE) {
                bail!("HTTP 407: the network proxy requires authentication. Check your proxy settings.");
            }
            bail!("HTTP 407: the server rejected both requests. Refresh the file in Chrome and try again.");
        }
        if status == StatusCode::UNAUTHORIZED {
            bail!("this site needs you to log in first (the server returned 401)");
        }
        bail!("server returned {status}");
    }
    let final_url = resp.url().clone();
    let h = resp.headers();
    if full_get && (status != StatusCode::OK || h.contains_key(CONTENT_RANGE) || !identity(h)) {
        bail!("The retry after HTTP 407 did not return a complete file.");
    }
    let header = |name| h.get(name).and_then(|v: &reqwest::header::HeaderValue| v.to_str().ok()).map(str::to_owned);

    let content_type = header(CONTENT_TYPE);
    let etag = header(ETAG);
    let last_modified = header(LAST_MODIFIED);
    let date = header(reqwest::header::DATE);

    let (total, ranges) = if empty {
        (Some(0), false)
    } else if status == StatusCode::PARTIAL_CONTENT {
        match header(CONTENT_RANGE).as_deref().and_then(exact_range) {
            Some((0, 0, n)) if identity(h) && resp.content_length().is_none_or(|l| l == 1) => (Some(n), true),
            _ => (None, false),
        }
    } else {
        (resp.content_length(), false)
    };

    let filename = header(CONTENT_DISPOSITION)
        .as_deref()
        .and_then(filename_from_disposition)
        .or_else(|| filename_from_url(&final_url))
        .map(|n| sanitize_filename(&n))
        .unwrap_or_else(|| "download".into());

    let whole = status == StatusCode::OK && identity(h);
    // Allowlist numerical range/length evidence and validator presence. Raw
    // ETags can contain user identifiers, so don't log their values.
    let length = header(reqwest::header::CONTENT_LENGTH).and_then(|s| s.parse::<u64>().ok());
    let range = header(CONTENT_RANGE).and_then(|s| exact_range(&s));
    let method = if full_get { "Range: bytes=0-0 → HTTP 407 · GET" } else { "Range: bytes=0-0" };
    let response = format!("{method} → HTTP {} · Content-Length: {} · Content-Range: {} · ETag: {} · Last-Modified: {}",
        status.as_u16(),
        length.map_or("absent".into(), |n| n.to_string()),
        range.map_or_else(|| if empty { "bytes */0" } else if h.contains_key(CONTENT_RANGE) { "invalid" } else { "absent" }.to_string(),
            |(a,b,n)| format!("bytes {a}-{b}/{n}")),
        match etag.as_deref() { None => "absent", Some(s) if s.starts_with("W/") => "weak", _ => "present" },
        if last_modified.is_some() { "present" } else { "absent" });
    let mut info = ProbeInfo { origin, final_url, total, ranges, filename, content_type, etag, last_modified, date, kept, response };
    // Moodle and others label files they don't know (.ipynb, for one) as web
    // pages. When the name says file, let the content decide.
    if is_html_type(info.content_type.as_deref()) && names_a_file(&info.filename) {
        let resp = if status == StatusCode::OK {
            Some(resp)
        } else {
            let request = asker
                .get(info.final_url.clone())
                .headers(plain_for(headers, &info.final_url))
                .headers(creds.bound_for(&info.origin, &info.final_url, kept))
                .header("Accept-Encoding", "identity")
                .header(RANGE, format!("bytes=0-{}", PEEK - 1));
            send(request).await.ok().filter(|r| r.status().is_success())
        };
        if let Some(resp) = resp.filter(|r| identity(r.headers())) {
            if !is_page(&info.filename, &peek(resp).await) {
                info.content_type = None;
            }
        }
        // The start of the body is used up: a download asks again.
        return Ok((info, None));
    }
    Ok((info, whole.then_some(resp)))
}

const PEEK: usize = 1024;

/// The first bytes of a body, as many as arrive in time.
async fn peek(mut resp: reqwest::Response) -> Vec<u8> {
    let mut head = Vec::new();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while head.len() < PEEK {
            let Ok(Some(chunk)) = resp.chunk().await else { break };
            head.extend_from_slice(&chunk);
        }
    })
    .await;
    head.truncate(PEEK);
    head
}

/// Does this Content-Type say "web page"?
pub fn is_html_type(content_type: Option<&str>) -> bool {
    let mime = content_type.unwrap_or_default().split(';').next().unwrap_or_default().trim();
    mime.eq_ignore_ascii_case("text/html") || mime.eq_ignore_ascii_case("application/xhtml+xml")
}

/// A name with an extension that isn't a web page's own.
fn names_a_file(name: &str) -> bool {
    const PAGES: [&str; 14] =
        ["htm", "html", "xhtml", "shtml", "mhtml", "php", "phtml", "asp", "aspx", "jsp", "jspx", "cfm", "cgi", "do"];
    let Some((_, ext)) = name.rsplit_once('.') else { return false };
    (1..=10).contains(&ext.len())
        && ext.bytes().all(|b| b.is_ascii_alphanumeric())
        && ext.bytes().any(|b| b.is_ascii_alphabetic())
        && !PAGES.contains(&ext.to_ascii_lowercase().as_str())
}

/// Is the body labelled as a web page really one? Unclear cases count as a
/// page, so a login or error page is never saved under a file's name.
fn is_page(name: &str, head: &[u8]) -> bool {
    // Formats that are never plain text: text here is an error message.
    const BINARY: [&str; 47] = [
        "zip", "rar", "7z", "gz", "xz", "tgz", "bz2", "tar", "zst", "iso", "exe", "msi", "msix", "appx", "apk", "dmg", "pkg",
        "deb", "rpm", "mp4", "mkv", "webm", "mov", "avi", "m4v", "flv", "wmv", "3gp", "mp3", "m4a", "flac", "wav", "ogg",
        "opus", "aac", "wma", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "epub", "odt", "jpg", "jpeg", "png",
    ];
    if head.starts_with(b"%PDF-") || head.contains(&0) {
        return false;
    }
    let ext = name.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    let text = String::from_utf8_lossy(head).to_ascii_lowercase();
    let text = text.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if matches!(ext.as_str(), "ipynb" | "json") {
        return !text.starts_with(['{', '[']);
    }
    text.is_empty()
        || text.starts_with('<')
        || text.contains("<html")
        || text.contains("<!doctype")
        || ext == "pdf"
        || BINARY.contains(&ext.as_str())
}

fn retry_without_range(resp: &reqwest::Response) -> bool {
    resp.status() == StatusCode::PROXY_AUTHENTICATION_REQUIRED
        && !resp.headers().contains_key(reqwest::header::PROXY_AUTHENTICATE)
}

/// `bytes 0-0/12345` -> 12345
pub fn content_range_total(v: &str) -> Option<u64> {
    v.rsplit('/').next()?.trim().parse().ok()
}

/// `bytes 100-200/12345` -> 100
pub fn content_range_start(v: &str) -> Option<u64> {
    let v = v.trim();
    let v = v.strip_prefix("bytes").unwrap_or(v).trim();
    v.split('-').next()?.trim().parse().ok()
}

fn filename_from_disposition(v: &str) -> Option<String> {
    let parts: Vec<&str> = v.split(';').map(str::trim).collect();
    for p in &parts {
        if p.get(..10).is_some_and(|s| s.eq_ignore_ascii_case("filename*=")) {
            let raw = p[10..].trim_matches('"');
            let enc = raw.splitn(3, '\'').nth(2).unwrap_or(raw);
            return Some(percent_decode_str(enc).decode_utf8_lossy().into_owned());
        }
    }
    for p in &parts {
        if p.get(..9).is_some_and(|s| s.eq_ignore_ascii_case("filename=")) {
            return Some(p[9..].trim_matches('"').to_owned());
        }
    }
    None
}

pub(crate) fn filename_from_url(u: &Url) -> Option<String> {
    let last = u.path_segments()?.filter(|s| !s.is_empty()).last()?;
    let name = percent_decode_str(last).decode_utf8_lossy().into_owned();
    (!name.is_empty()).then_some(name)
}

/// Make a name safe for Windows (and everything else).
pub fn sanitize_filename(name: &str) -> String {
    let shown = name.chars().filter(|c| !crate::safety::changes_direction(*c));
    let mut s: String = shown.map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
    s = s.trim().trim_end_matches(['.', ' ']).to_string();
    let mut units = 0;
    s = s
        .chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= 200
        })
        .collect();
    s.truncate(s.trim_end_matches(['.', ' ']).len());
    if crate::safety::is_device_name(&s) {
        s.insert(0, '_');
    }
    if s.is_empty() {
        "download".into()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_content_range() {
        assert_eq!(content_range_total("bytes 0-0/12345"), Some(12345));
        assert_eq!(content_range_total("bytes 0-0/*"), None);
        assert_eq!(content_range_start("bytes 100-200/300"), Some(100));
    }

    #[test]
    fn rejects_invalid_spans() {
        for raw in ["items 0-1/3", "bytes 1-0/2", "bytes 0-2/2", "bytes 0-1/*", "bytes 0-0/0", "bytes 1-2/3,4-5/6"] {
            assert_eq!(exact_range(raw), None);
        }
        assert_eq!(exact_range("bytes 1-2/3"), Some((1, 2, 3)));
    }

    #[test]
    fn validators() {
        let origin = Url::parse("https://example.org/file").unwrap();
        let mut info = ProbeInfo {
            origin: origin.clone(),
            final_url: origin,
            total: Some(3),
            ranges: true,
            filename: "file".into(),
            content_type: None,
            etag: None,
            last_modified: Some("Sun, 06 Nov 1994 08:49:37 GMT".into()),
            date: None,
            kept: true,
            response: String::new(),
        };
        assert_eq!(info.validator(), None);
        info.date = Some("Sun, 06 Nov 1994 08:49:45 GMT".into());
        assert_eq!(info.validator(), None);
        info.date = Some("Sun, 06 Nov 1994 08:50:37 GMT".into());
        assert_eq!(info.validator(), info.last_modified.as_deref());
        info.etag = Some("W/\"version\"".into());
        assert_eq!(info.validator(), None);
        info.etag = Some("\"v2\"".into());
        assert_eq!(info.validator(), Some("\"v2\""));
    }

    #[test]
    fn parses_disposition() {
        assert_eq!(filename_from_disposition(r#"attachment; filename="a b.zip""#).unwrap(), "a b.zip");
        assert_eq!(filename_from_disposition("attachment; filename=x.bin; filename*=UTF-8''%E0%B6%85.mp4").unwrap(), "අ.mp4");
    }

    #[test]
    fn tells_mislabelled_files_from_pages() {
        for name in ["Android_Malware.ipynb", "a.csv", "setup.EXE", "x.7z"] {
            assert!(names_a_file(name), "{name}");
        }
        for name in ["download", "index.php", "Page.HTML", "v1.2", "view.", "some.long sentence"] {
            assert!(!names_a_file(name), "{name}");
        }
        let file = |name: &str, head: &[u8]| !is_page(name, head);
        assert!(file("a.ipynb", b"{ \"nbformat\": 4, \"text/html\": \"<html>\""));
        assert!(file("a.csv", b"\xef\xbb\xbfid,name\n1,x"));
        assert!(file("a.pdf", b"%PDF-1.7\n"));
        assert!(file("a.zip", b"PK\x03\x04\x14\0\0\0"));
        // Login pages and error messages stay pages, whatever the name says.
        assert!(!file("a.ipynb", b"\n <!DOCTYPE html><title>Log in"));
        assert!(!file("a.ipynb", b"Session expired"));
        assert!(!file("a.csv", b"Notice: x<br>\n<html>"));
        assert!(!file("a.zip", b"This link has expired"));
        assert!(!file("a.pdf", b"Access denied"));
        assert!(!file("a.csv", b""));
    }

    #[test]
    fn sanitizes() {
        assert_eq!(sanitize_filename("a/b:c?.mp4"), "a_b_c_.mp4");
        assert_eq!(sanitize_filename("con.txt"), "_con.txt");
        assert_eq!(sanitize_filename("  ..."), "download");
        assert_eq!(sanitize_filename("COM\u{b9} .zip"), "_COM\u{b9} .zip");
        // Shown as "movieexe.mp4", but it is a program.
        assert_eq!(sanitize_filename("movie\u{202e}4pm.exe"), "movie4pm.exe");
        // Sinhala needs its invisible joiner.
        assert_eq!(sanitize_filename("\u{dc1}\u{dca}\u{200d}\u{dbb}\u{dd3}.mp4"), "\u{dc1}\u{dca}\u{200d}\u{dbb}\u{dd3}.mp4");
    }
}
