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
}

/// Ask for the first byte only. A `206` with a full `Content-Range` means the
/// server supports ranged (multi-connection) downloads.
pub async fn probe(client: &Client, url: &str) -> Result<ProbeInfo> {
    probe_with(client, url, &Default::default()).await
}

/// Same as [`probe`], sending extra headers (Referer, Cookie, ...).
pub async fn probe_with(client: &Client, url: &str, headers: &reqwest::header::HeaderMap) -> Result<ProbeInfo> {
    let resp = client.get(url).headers(headers.clone()).header(RANGE, "bytes=0-0").send().await?;
    let status = resp.status();
    if !status.is_success() {
        bail!("server returned {status}");
    }
    let final_url = resp.url().clone();
    let h = resp.headers();
    let header = |name| h.get(name).and_then(|v: &reqwest::header::HeaderValue| v.to_str().ok()).map(str::to_owned);

    let content_type = header(CONTENT_TYPE);
    let etag = header(ETAG);
    let last_modified = header(LAST_MODIFIED);

    let (total, ranges) = if status == StatusCode::PARTIAL_CONTENT {
        let total = header(CONTENT_RANGE).as_deref().and_then(content_range_total);
        (total, total.is_some())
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
    Ok(ProbeInfo { origin, final_url, total, ranges, filename, content_type, etag, last_modified })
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
        if p.len() > 10 && p[..10].eq_ignore_ascii_case("filename*=") {
            let raw = p[10..].trim_matches('"');
            let enc = raw.splitn(3, '\'').nth(2).unwrap_or(raw);
            return Some(percent_decode_str(enc).decode_utf8_lossy().into_owned());
        }
    }
    for p in &parts {
        if p.len() > 9 && p[..9].eq_ignore_ascii_case("filename=") {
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
    let mut s: String = name
        .chars()
        .map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c })
        .collect();
    s = s.trim().trim_end_matches(['.', ' ']).to_string();
    if s.chars().count() > 200 {
        s = s.chars().take(200).collect();
    }
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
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
    fn parses_disposition() {
        assert_eq!(filename_from_disposition(r#"attachment; filename="a b.zip""#).unwrap(), "a b.zip");
        assert_eq!(
            filename_from_disposition("attachment; filename=x.bin; filename*=UTF-8''%E0%B6%85.mp4").unwrap(),
            "අ.mp4"
        );
    }

    #[test]
    fn sanitizes() {
        assert_eq!(sanitize_filename("a/b:c?.mp4"), "a_b_c_.mp4");
        assert_eq!(sanitize_filename("con.txt"), "_con.txt");
        assert_eq!(sanitize_filename("  ..."), "download");
    }
}
