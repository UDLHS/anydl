//! Probing a URL: size, range support, file name, content type.

use anyhow::{bail, Result};
use percent_encoding::percent_decode_str;
use reqwest::{
    header::{CONTENT_DISPOSITION, CONTENT_RANGE, CONTENT_TYPE, ETAG, LAST_MODIFIED, RANGE},
    Client, StatusCode,
};
use url::Url;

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
}

impl ProbeInfo {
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

/// Would a browser send this site's cookies to `to` after a redirect from
/// `from`? Same host, and never from HTTPS down to plain HTTP.
pub fn same_site(from: &Url, to: &Url) -> bool {
    let upgrade = from.scheme() == "http" && to.scheme() == "https" && from.port().is_none() && to.port().is_none();
    from.host_str().map(str::to_ascii_lowercase) == to.host_str().map(str::to_ascii_lowercase)
        && (upgrade || (from.scheme() == to.scheme() && from.port_or_known_default() == to.port_or_known_default()))
}

pub fn identity(h: &reqwest::header::HeaderMap) -> bool {
    h.get_all(reqwest::header::CONTENT_ENCODING).iter().all(|v| v.as_bytes().eq_ignore_ascii_case(b"identity"))
}

/// Ask for the first byte only. A `206` with a full `Content-Range` means the
/// server supports ranged (multi-connection) downloads.
pub async fn probe(client: &Client, url: &str) -> Result<ProbeInfo> {
    probe_with(client, url, &Default::default()).await
}

/// Same as [`probe`], sending extra headers (Referer, Cookie, ...).
pub async fn probe_with(client: &Client, url: &str, headers: &reqwest::header::HeaderMap) -> Result<ProbeInfo> {
    // A manually constructed Cookie header belongs to this site only. Follow
    // redirects by hand: keep credentials while they stay on the same host
    // (as a browser would), drop them once the link leaves it.
    let private = headers.contains_key("cookie") || headers.contains_key("authorization");
    let scoped;
    let first = if private {
        scoped = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(std::time::Duration::from_secs(15))
            .build()?;
        &scoped
    } else {
        client
    };
    let mut resp = first
        .get(url)
        .headers(headers.clone())
        .header("Accept-Encoding", "identity")
        .header(RANGE, "bytes=0-0")
        .timeout(std::time::Duration::from_secs(30))
        .send()
        .await
        .map_err(reqwest::Error::without_url)?;
    let mut hops = 0;
    while private && resp.status().is_redirection() {
        hops += 1;
        anyhow::ensure!(hops <= 10, "too many redirects");
        let location = resp.headers().get("location").ok_or_else(|| anyhow::anyhow!("missing redirect target"))?.to_str()?;
        let target = resp.url().join(location)?;
        let keep = same_site(resp.url(), &target);
        let (next, extra) = if keep { (first, headers.clone()) } else { (client, Default::default()) };
        resp = next
            .get(target)
            .headers(extra)
            .header("Accept-Encoding", "identity")
            .header(RANGE, "bytes=0-0")
            .timeout(std::time::Duration::from_secs(30))
            .send()
            .await
            .map_err(reqwest::Error::without_url)?;
        if !keep {
            break; // `client` follows any further redirects itself
        }
    }
    let status = resp.status();
    let empty =
        status == StatusCode::RANGE_NOT_SATISFIABLE && resp.headers().get(CONTENT_RANGE).is_some_and(|v| v == "bytes */0");
    if !status.is_success() && !empty {
        bail!("server returned {status}");
    }
    let final_url = resp.url().clone();
    let h = resp.headers();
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

    drop(resp);
    let origin = Url::parse(url).unwrap_or_else(|_| final_url.clone());
    Ok(ProbeInfo { origin, final_url, total, ranges, filename, content_type, etag, last_modified, date })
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

fn filename_from_url(u: &Url) -> Option<String> {
    let last = u.path_segments()?.filter(|s| !s.is_empty()).last()?;
    let name = percent_decode_str(last).decode_utf8_lossy().into_owned();
    (!name.is_empty()).then_some(name)
}

/// Make a name safe for Windows (and everything else).
pub fn sanitize_filename(name: &str) -> String {
    let mut s: String = name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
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
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2",
        "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    if RESERVED.contains(&stem.as_str()) {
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
    fn credentials_stay_on_one_site() {
        let u = |s| Url::parse(s).unwrap();
        assert!(same_site(&u("https://files.example.org/get?id=1"), &u("https://files.example.org/blob/a.zip")));
        assert!(same_site(&u("http://example.org/a"), &u("https://example.org/a")));
        assert!(!same_site(&u("https://example.org/a"), &u("http://example.org/a")));
        assert!(!same_site(&u("https://example.org/a"), &u("https://cdn.example.org/a")));
        assert!(!same_site(&u("https://example.org/a"), &u("https://example.org:8443/a")));
        assert!(!same_site(&u("https://github.com/x"), &u("https://release-assets.githubusercontent.com/x")));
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
    fn sanitizes() {
        assert_eq!(sanitize_filename("a/b:c?.mp4"), "a_b_c_.mp4");
        assert_eq!(sanitize_filename("con.txt"), "_con.txt");
        assert_eq!(sanitize_filename("  ..."), "download");
    }
}
