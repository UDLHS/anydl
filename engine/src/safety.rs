//! What protects the user from the sites and torrents they download from.

use anyhow::{bail, Context, Result};
use std::path::Path;

/// Far more than any real web page or .torrent file.
pub const MOST_PAGE: usize = 16 << 20;
pub const MOST_TORRENT: usize = 64 << 20;

/// The whole answer, unless it is bigger than `most`: a server that never
/// stops sending would otherwise fill the memory.
pub async fn read_limited(mut answer: reqwest::Response, most: usize) -> Result<Vec<u8>> {
    if answer.content_length().is_some_and(|l| l > most as u64) {
        bail!("the server sent far more than expected");
    }
    let mut out = Vec::new();
    while let Some(chunk) = answer.chunk().await.context("the connection broke")? {
        if out.len() + chunk.len() > most {
            bail!("the server sent far more than expected");
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// Like [`read_limited`], as text.
pub async fn read_text(answer: reqwest::Response, most: usize) -> Result<String> {
    Ok(String::from_utf8_lossy(&read_limited(answer, most).await?).into_owned())
}

/// Invisible characters that change the direction of the text after them.
/// With U+202E in it, "video[U+202E]4pm.exe" is shown as "videoexe.mp4".
pub fn changes_direction(c: char) -> bool {
    matches!(c, '\u{200e}' | '\u{200f}' | '\u{61c}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Names that mean a device to Windows, whatever follows the first dot.
pub fn is_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_lowercase();
    if ["con", "prn", "aux", "nul", "conin$", "conout$"].contains(&stem.as_str()) {
        return true;
    }
    // Windows takes the small raised digits for normal ones here.
    let number = stem.strip_prefix("com").or_else(|| stem.strip_prefix("lpt"));
    number.is_some_and(|n| matches!(n.chars().collect::<Vec<_>>()[..], ['1'..='9' | '¹' | '²' | '³']))
}

/// The extension for a video, sound or picture that a site describes. The site
/// may call it anything, and "funny.bat" would run when it is opened. What
/// isn't known gets `otherwise`: players look at the content, not the name.
pub fn media_ext<'a>(ext: &'a str, otherwise: &'a str) -> &'a str {
    const KNOWN: [&str; 66] = [
        "3g2", "3gp", "avi", "divx", "f4v", "flv", "m2t", "m2ts", "m2v", "m4v", "mk3d", "mkv", "mov", "mp4", "mpeg", "mpg", "mts",
        "ogv", "ogx", "rm", "rmvb", "ts", "vob", "webm", "wmv", "asf", "ismv", // video
        "3ga", "aac", "ac3", "aif", "aiff", "alac", "amr", "ape", "dts", "eac3", "ec3", "f4a", "f4b", "flac", "m4a", "m4b", "m4r",
        "mka", "mogg", "mp2", "mp3", "mpga", "oga", "ogg", "opus", "spx", "wav", "weba", "wma", // sound
        "avif", "bmp", "gif", "heic", "heif", "jpeg", "jpg", "jxl", "png", "webp", // pictures
    ];
    if KNOWN.iter().any(|k| k.eq_ignore_ascii_case(ext)) { ext } else { otherwise }
}

/// Tell Windows that a file came from the internet, as browsers do. SmartScreen
/// then checks programs before they run, and Office opens documents read-only.
/// `link` is only noted without its path, which can hold a private key.
/// Drives that can't store it (FAT) are fine: the download itself worked.
#[cfg(windows)]
pub fn mark_from_internet(file: &Path, link: &str) {
    let from = match url::Url::parse(link) {
        Ok(u) if matches!(u.scheme(), "http" | "https") => format!("{}/", u.origin().ascii_serialization()),
        _ => "about:internet".into(),
    };
    let mut stream = file.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    let _ = std::fs::write(stream, format!("[ZoneTransfer]\r\nZoneId=3\r\nHostUrl={from}\r\n"));
}
#[cfg(not(windows))]
pub fn mark_from_internet(_file: &Path, _link: &str) {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn only_media_keeps_its_extension() {
        for ok in ["mp4", "MKV", "m4a", "webp"] {
            assert_eq!(media_ext(ok, "mp4"), ok);
        }
        for bad in ["exe", "bat", "scr", "apk", "lnk", "", "..\\..\\x", "mp4/../../x.exe", "mp4.exe", "x-msdownload", "url", "mp4 "] {
            assert_eq!(media_ext(bad, "mp4"), "mp4", "{bad:?}");
        }
    }

    #[test]
    fn knows_device_names() {
        for bad in ["CON", "nul.txt", "aux .mp4", "com1.tar.gz", "LPT9", "COM¹", "conout$"] {
            assert!(is_device_name(bad), "{bad:?}");
        }
        for ok in ["console", "com10", "com", "lpt0.txt", "nullable", ""] {
            assert!(!is_device_name(ok), "{ok:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn marks_a_file_without_private_parts_of_the_link() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("setup.exe");
        std::fs::write(&file, "MZ").unwrap();
        let note = || std::fs::read_to_string(dir.path().join("setup.exe:Zone.Identifier")).unwrap();
        mark_from_internet(&file, "https://user:pass@example.com:8443/secret/setup.exe?token=abc");
        assert_eq!(note(), "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=https://example.com:8443/\r\n");
        mark_from_internet(&file, "magnet:?xt=urn:btih:abc");
        assert!(note().contains("ZoneId=3") && note().contains("about:internet"));
        assert_eq!(std::fs::read(&file).unwrap(), b"MZ");
    }

    /// A server that says nothing about the size and never stops.
    #[tokio::test]
    async fn endless_answers_are_cut_off() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let link = format!("http://{}/", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in server.incoming() {
                let mut stream = stream.unwrap();
                let _ = stream.read(&mut [0; 2048]);
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n");
                while stream.write_all(&[b'a'; 65536]).is_ok() {}
            }
        });
        let client = reqwest::Client::new();
        let wait = std::time::Duration::from_secs(20);
        let page = tokio::time::timeout(wait, async { read_text(client.get(&link).send().await.unwrap(), 1 << 20).await });
        assert!(page.await.expect("kept reading").is_err());
        let scan = tokio::time::timeout(wait, crate::scan::scan_page(&client, &link));
        assert!(scan.await.expect("kept reading").is_err());
    }
}
