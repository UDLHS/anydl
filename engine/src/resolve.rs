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

/// Code hosts show a file on a preview page whose address ends in the file's
/// name (github.com/…/blob/main/slides.pdf). Give the address of the file
/// itself, on the same host; any other link comes back unchanged.
pub fn raw_link(link: url::Url) -> url::Url {
    let host = link.host_str().unwrap_or_default().trim_start_matches("www.").to_ascii_lowercase();
    let Some(mut parts) = link.path_segments().map(|s| s.map(str::to_owned).collect::<Vec<_>>()) else { return link };
    let is = |i: usize, name: &str| parts.get(i).is_some_and(|p| p == name);
    // Folders live under the same address as files here, so look for a dot.
    let file = parts.last().is_some_and(|p| p.contains('.'));
    let found = match host.as_str() {
        // owner / repo / blob / branch / file
        "github.com" if is(2, "blob") && parts.len() > 4 => Some((2, "raw")),
        // [datasets|spaces /] [owner /] repo / blob / branch / file
        "huggingface.co" => (1..=3).find(|&i| is(i, "blob") && parts.len() > i + 2).map(|i| (i, "resolve")),
        // owner / repo / src / branch|tag|commit / name / file
        "codeberg.org" | "gitea.com"
            if is(2, "src") && file && parts.len() > 5 && ["branch", "tag", "commit"].iter().any(|k| is(3, k)) =>
        {
            Some((2, "raw"))
        }
        // owner / repo / src / branch / file
        "bitbucket.org" if is(2, "src") && file && parts.len() > 4 => Some((2, "raw")),
        // GitLab, on any host: group / … / repo / - / blob / branch / file
        _ => parts
            .windows(2)
            .position(|w| w[0] == "-" && w[1] == "blob")
            .filter(|&i| i >= 2 && parts.len() > i + 3)
            .map(|i| (i + 1, "raw")),
    };
    let Some((at, word)) = found.filter(|_| parts.last().is_some_and(|p| !p.is_empty())) else { return link };
    parts[at] = word.to_owned();
    let mut raw = link;
    raw.set_path(&parts.join("/"));
    // Only about the preview (?plain=1, #L10).
    raw.set_query(None);
    raw.set_fragment(None);
    raw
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
    fn preview_pages_lead_to_the_file() {
        let raw = |s: &str| raw_link(url::Url::parse(s).unwrap()).to_string();
        for (page, file) in [
            ("https://github.com/o/r/blob/main/slides/a%20b.pdf?plain=1#L3", "https://github.com/o/r/raw/main/slides/a%20b.pdf"),
            ("https://github.com/o/r/blob/main/LICENSE", "https://github.com/o/r/raw/main/LICENSE"),
            ("https://git.uni.edu/g/sub/r/-/blob/main/x.csv?ref_type=heads", "https://git.uni.edu/g/sub/r/-/raw/main/x.csv"),
            ("https://huggingface.co/o/m/blob/main/model.bin", "https://huggingface.co/o/m/resolve/main/model.bin"),
            ("https://huggingface.co/gpt2/blob/main/a.json", "https://huggingface.co/gpt2/resolve/main/a.json"),
            ("https://huggingface.co/datasets/o/d/blob/main/d.csv", "https://huggingface.co/datasets/o/d/resolve/main/d.csv"),
            ("https://codeberg.org/o/r/src/branch/main/a.md", "https://codeberg.org/o/r/raw/branch/main/a.md"),
            ("https://bitbucket.org/o/r/src/main/a.md", "https://bitbucket.org/o/r/raw/main/a.md"),
        ] {
            assert_eq!(raw(page), file);
            assert_eq!(raw(file), file);
        }
        for same in [
            "https://github.com/o/r",
            "https://github.com/o/r/tree/main/blob/x.pdf",
            "https://github.com/o/r/blob/main/",
            "https://github.com/o/r/releases/download/v1/a.zip?x=1",
            "https://codeberg.org/o/r/src/branch/main/folder",
            "https://example.org/o/r/blob/main/a.pdf?x=1",
        ] {
            assert_eq!(raw(same), same);
        }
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
