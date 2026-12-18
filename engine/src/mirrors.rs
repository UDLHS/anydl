//! Speed v3: finding other servers with the same file.
//!
//! Many open-source download sites run a mirror redirector that sends each
//! visitor to one mirror, often a slow or far one. The redirector can also
//! list all its mirrors: MirrorCache / MirrorBrain answer `<link>.meta4`
//! (Metalink 4, with a SHA-256 of the file) and mirrorbits answers
//! `<link>?mirrorlist` (an HTML table). We download from the fastest few at
//! once; the engine gives more of the file to whichever is fastest.

use anyhow::Result;
use futures_util::{stream, StreamExt};
use reqwest::{header::RANGE, Client, StatusCode};
use std::time::{Duration, Instant};
use url::Url;

/// Below this size, looking for mirrors costs more time than it saves.
pub const MIN_SIZE: u64 = 16 << 20;
/// How many mirrors to use at once (besides the one we were sent to).
const USE: usize = 4;
/// How many to test before picking.
const TEST: usize = 16;
/// Bytes compared between the original and a mirror to prove it's the same file.
const SAMPLE: u64 = 16 << 10;

#[derive(Debug, Default, Clone)]
pub struct Found {
    /// Mirrors that answered with the same size and the same first bytes, fastest first.
    pub urls: Vec<Url>,
    /// SHA-256 from Metalink, to check the finished file.
    pub sha256: Option<String>,
}

/// Look for mirrors of `origin` (the link as given; `final_url` is where it
/// redirected). Never fails: no mirrors is a normal answer.
pub async fn find(client: &Client, origin: &Url, final_url: &Url, total: u64) -> Found {
    if total < MIN_SIZE || origin.scheme() != "https" || origin.query().is_some() {
        return Found::default();
    }
    // Generous: this runs while the download fills the line, so everything is slow.
    let t = Duration::from_secs(20);
    let (meta, list) =
        tokio::join!(tokio::time::timeout(t, metalink(client, origin)), tokio::time::timeout(t, mirrorlist(client, origin)),);
    let (mut cands, sha256) = meta.ok().flatten().unwrap_or_default();
    if sha256.is_none() {
        return Found::default();
    }
    if cands.is_empty() {
        cands = list.ok().flatten().unwrap_or_default();
    }
    let name = last_segment(final_url).or_else(|| last_segment(origin));
    cands.retain(|u| {
        u.scheme().starts_with("http") && u.host_str() != final_url.host_str() && (name.is_none() || last_segment(u) == name)
    });
    cands.dedup();
    if cands.is_empty() {
        return Found { urls: vec![], sha256 };
    }

    // The first bytes from where we were sent, to compare against.
    let Some(reference) = sample(client, final_url, total).await.map(|(b, _)| b) else {
        return Found { urls: vec![], sha256 };
    };
    let mut ok: Vec<(Duration, Url)> = stream::iter(cands.into_iter().take(TEST))
        .map(|u| {
            let reference = &reference;
            async move {
                let (bytes, took) = sample(client, &u, total).await?;
                (bytes == *reference).then_some((took, u))
            }
        })
        .buffer_unordered(TEST)
        .filter_map(|x| async move { x })
        .collect()
        .await;
    ok.sort_by_key(|(d, _)| *d);
    Found { urls: ok.into_iter().take(USE).map(|(_, u)| u).collect(), sha256 }
}

/// GET the first bytes; Some((bytes, time)) only if the server has a file of
/// the same size and supports ranges.
async fn sample(client: &Client, u: &Url, total: u64) -> Option<(Vec<u8>, Duration)> {
    let t0 = Instant::now();
    let fut = async {
        let r = client.get(u.clone()).header(RANGE, format!("bytes=0-{}", SAMPLE.min(total) - 1)).send().await.ok()?;
        if r.status() != StatusCode::PARTIAL_CONTENT {
            return None;
        }
        let size = r
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(crate::probe::content_range_total)?;
        if size != total {
            return None;
        }
        let mut b = vec![];
        let mut stream = r.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.ok()?;
            if b.len() + chunk.len() > SAMPLE as usize {
                return None;
            }
            b.extend_from_slice(&chunk);
        }
        (b.len() == SAMPLE as usize).then_some(b)
    };
    let bytes = tokio::time::timeout(Duration::from_secs(12), fut).await.ok()??;
    Some((bytes, t0.elapsed()))
}

fn last_segment(u: &Url) -> Option<String> {
    u.path_segments()?.last().filter(|s| !s.is_empty()).map(str::to_string)
}

/// `<link>.meta4` (Metalink 4). Returns mirror URLs by priority and the SHA-256.
async fn metalink(client: &Client, origin: &Url) -> Option<(Vec<Url>, Option<String>)> {
    let mut u = origin.clone();
    u.set_query(None);
    u.set_fragment(None);
    let u = Url::parse(&format!("{u}.meta4")).ok()?;
    let r = client.get(u).header("Accept", "application/metalink4+xml").send().await.ok()?;
    if !r.status().is_success() || r.url().scheme() != "https" || r.url().origin() != origin.origin() {
        return None;
    }
    let mut bytes = Vec::new();
    let mut stream = r.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.ok()?;
        if bytes.len() + chunk.len() > 2_097_152 {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    let text = String::from_utf8(bytes).ok()?;
    parse_metalink(&text)
}

pub fn parse_metalink(text: &str) -> Option<(Vec<Url>, Option<String>)> {
    if !text.contains("<metalink") {
        return None;
    }
    let mut urls: Vec<(u32, Url)> = Vec::new();
    for part in text.split("<url").skip(1) {
        let Some((attrs, rest)) = part.split_once('>') else { continue };
        let Some((body, _)) = rest.split_once("</url>") else { continue };
        let prio =
            attrs.split("priority=\"").nth(1).and_then(|p| p.split('"').next()).and_then(|p| p.parse().ok()).unwrap_or(999);
        if let Ok(u) = Url::parse(xml_unescape(body.trim()).as_str()) {
            urls.push((prio, u));
        }
    }
    urls.sort_by_key(|(p, _)| *p);
    let sha256 = text
        .split("<hash type=\"sha-256\">")
        .nth(1)
        .and_then(|h| h.split('<').next())
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    Some((urls.into_iter().map(|(_, u)| u).collect(), sha256))
}

/// `<link>?mirrorlist` (mirrorbits): an HTML page linking the file on each mirror.
async fn mirrorlist(client: &Client, origin: &Url) -> Option<Vec<Url>> {
    let mut u = origin.clone();
    u.set_query(Some("mirrorlist"));
    let r = client.get(u).send().await.ok()?;
    if !r.status().is_success() || r.url().scheme() != "https" || r.url().origin() != origin.origin() {
        return None;
    }
    let mut bytes = Vec::new();
    let mut stream = r.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.ok()?;
        if bytes.len() + chunk.len() > 2_097_152 {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    let text = String::from_utf8(bytes).ok()?;
    let name = last_segment(origin)?;
    let mut out = Vec::new();
    for part in text.split("href=\"").skip(1) {
        let Some(link) = part.split('"').next() else { continue };
        if let Ok(u) = Url::parse(&xml_unescape(link)) {
            if last_segment(&u).as_deref() == Some(name.as_str()) && !out.contains(&u) {
                out.push(u);
            }
        }
    }
    Some(out)
}

fn xml_unescape(s: &str) -> String {
    s.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'")
}

/// SHA-256 of a file, as lowercase hex.
pub fn sha256_file(path: &std::path::Path) -> Result<String> {
    sha256_reader(std::fs::File::open(path)?)
}

pub fn sha256_reader(mut f: std::fs::File) -> Result<String> {
    use std::io::Seek;
    f.rewind()?;
    use sha2::{Digest, Sha256};
    use std::io::Read;

    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_metalink() {
        let x = r#"<?xml version="1.0"?><metalink xmlns="urn:ietf:params:xml:ns:metalink"><file name="a.iso">
<hash type="sha-256">47CF6FB5EE3F3D5414F171C4B9D62C57165B0E09464B88A315B31193C09916EE</hash>
<url location="DE" priority="2">https://b.example/a.iso</url>
<url location="SG" priority="1">https://a.example/a.iso?x=1&amp;y=2</url></file></metalink>"#;
        let (urls, sha) = parse_metalink(x).unwrap();
        assert_eq!(urls[0].as_str(), "https://a.example/a.iso?x=1&y=2");
        assert_eq!(urls.len(), 2);
        assert_eq!(sha.unwrap(), "47cf6fb5ee3f3d5414f171c4b9d62c57165b0e09464b88a315b31193c09916ee");
        assert!(parse_metalink("<html>").is_none());
    }
}
