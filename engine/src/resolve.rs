//! Turn any pasted text into links, and work out what each link is.

use crate::probe::{probe, ProbeInfo};
use anyhow::Result;
use reqwest::Client;

#[allow(dead_code)] // Stream/Page/Torrent payloads are used in later phases
pub enum Kind {
    /// A file we can download directly.
    Direct(ProbeInfo),
    /// HLS / DASH playlist (phase 2).
    Stream(ProbeInfo),
    /// A web page: YouTube, Instagram, etc. Media extraction comes in phase 2.
    Page(ProbeInfo),
    /// `.torrent` file (torrent phase).
    Torrent(ProbeInfo),
    /// `magnet:` link (torrent phase).
    Magnet,
}

/// Pull every http(s) and magnet link out of arbitrary text: a pasted chat
/// message, a list, a whole web page's text.
pub fn extract_links(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.split(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == '<' || c == '>') {
        let lower = raw.to_ascii_lowercase();
        let start = ["https://", "http://", "magnet:?"].iter().filter_map(|p| lower.find(p)).min();
        let Some(start) = start else { continue };
        let link = raw[start..].trim_end_matches([')', ']', '}', ',', '.', ';', '!']);
        if link.len() > 10 && !out.iter().any(|l| l == link) {
            out.push(link.to_owned());
        }
    }
    out
}

/// Sites where the link is always a page with media, never a direct file.
/// These go straight to the media extractor without probing.
pub fn is_media_site(link: &str) -> bool {
    const HOSTS: [&str; 24] = [
        "youtube.com", "youtu.be", "youtube-nocookie.com", "instagram.com", "facebook.com", "fb.watch",
        "x.com", "twitter.com", "tiktok.com", "vimeo.com", "dailymotion.com", "twitch.tv",
        "reddit.com", "redd.it", "soundcloud.com", "bandcamp.com", "pinterest.com", "threads.net",
        "linkedin.com", "bilibili.com", "rumble.com", "streamable.com", "kick.com", "bsky.app",
    ];
    let Ok(u) = url::Url::parse(link) else { return false };
    let Some(host) = u.host_str() else { return false };
    let host = host.to_ascii_lowercase();
    HOSTS.iter().any(|h| host == *h || host.ends_with(&format!(".{h}")))
}

pub async fn resolve(client: &Client, link: &str) -> Result<Kind> {
    if link.to_ascii_lowercase().starts_with("magnet:") {
        return Ok(Kind::Magnet);
    }
    Ok(classify(probe(client, link).await?))
}

/// Like [`resolve`], sending extra headers (Referer, Cookie from the browser).
pub async fn resolve_with(client: &Client, link: &str, headers: &reqwest::header::HeaderMap) -> Result<Kind> {
    if link.to_ascii_lowercase().starts_with("magnet:") {
        return Ok(Kind::Magnet);
    }
    Ok(classify(crate::probe::probe_with(client, link, headers).await?))
}

/// Like [`resolve_with`], with scoped browser cookies and bound credentials.
pub async fn resolve_auth(
    client: &Client,
    link: &str,
    headers: &reqwest::header::HeaderMap,
    creds: &crate::auth::Credentials,
    user_agent: &str,
) -> Result<Kind> {
    if link.to_ascii_lowercase().starts_with("magnet:") {
        return Ok(Kind::Magnet);
    }
    Ok(classify(crate::probe::probe_auth(client, link, headers, creds, user_agent).await?))
}

pub fn classify(info: ProbeInfo) -> Kind {
    let ct = info.content_type.as_deref().unwrap_or("").to_ascii_lowercase();
    let path = info.final_url.path().to_ascii_lowercase();

    if ct.contains("bittorrent") || path.ends_with(".torrent") {
        Kind::Torrent(info)
    } else if ct.contains("mpegurl") || ct.contains("dash+xml") || path.ends_with(".m3u8") || path.ends_with(".mpd") {
        Kind::Stream(info)
    } else if ct.starts_with("text/html") || ct.starts_with("application/xhtml") {
        Kind::Page(info)
    } else {
        Kind::Direct(info)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spots_media_sites() {
        assert!(is_media_site("https://www.youtube.com/watch?v=x"));
        assert!(is_media_site("https://youtu.be/x"));
        assert!(is_media_site("https://m.facebook.com/watch/?v=1"));
        assert!(is_media_site("https://x.com/a/status/1"));
        assert!(!is_media_site("https://notyoutube.com/x"));
        assert!(!is_media_site("https://dl.google.com/go.zip"));
    }

    #[test]
    fn extracts_links_from_messy_text() {
        let t = "look (https://a.com/x.zip), also\nhttp://b.org/y?z=1. and magnet:?xt=urn:btih:abc \"https://a.com/x.zip\"";
        assert_eq!(
            extract_links(t),
            vec!["https://a.com/x.zip", "http://b.org/y?z=1", "magnet:?xt=urn:btih:abc"]
        );
    }
}
