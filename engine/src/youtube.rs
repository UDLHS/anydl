//! A quick look at one YouTube video: title, length and qualities, read from
//! the video page with a single request.
//!
//! yt-dlp needs several requests and a script run to get real stream links,
//! which the "Download File Info" dialog doesn't show. It still does that work
//! when the download starts, and for everything this module says None to.

use crate::media::{qualities, MediaInfo};
use reqwest::header::{ACCEPT_ENCODING, ACCEPT_LANGUAGE, COOKIE};
use serde_json::{json, Value};
use std::{io::Read, time::Duration};

/// Slower than this and yt-dlp may as well be asked.
const PATIENCE: Duration = Duration::from_secs(8);
/// A video page is about 1.5 MB.
const MAX_PAGE: u64 = 16 * 1024 * 1024;

/// The video a link points to. None for playlists, channels and anything else.
pub fn video_id(link: &str) -> Option<String> {
    let u = url::Url::parse(link.trim()).ok().filter(|u| matches!(u.scheme(), "http" | "https"))?;
    let host = u.host_str()?.to_ascii_lowercase();
    let query = |k: &str| u.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned());
    // "watch?v=…&list=…" is offered as the whole playlist.
    if query("list").is_some() {
        return None;
    }
    let mut path = u.path_segments()?;
    let id = match host.trim_start_matches("www.") {
        "youtu.be" => path.next().map(str::to_owned),
        "youtube.com" | "m.youtube.com" | "music.youtube.com" => match path.next()? {
            "watch" => query("v"),
            "shorts" | "live" | "embed" => path.next().map(str::to_owned),
            _ => None,
        },
        _ => None,
    }?;
    is_id(&id).then_some(id)
}

fn is_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// A Mix never ends. This many videos are what YouTube shows beside the player.
pub const MIX_ITEMS: &str = "1:25";

/// The link that opens a YouTube Mix, for any link to one. Mixes have no
/// playlist page, and "My Mix" (RDMM…) opens only for its owner: the public
/// Mix of the same video is used. None for everything else.
pub fn mix(link: &str) -> Option<String> {
    let u = url::Url::parse(link.trim()).ok().filter(|u| matches!(u.scheme(), "http" | "https"))?;
    let host = u.host_str()?.to_ascii_lowercase();
    if !matches!(host.trim_start_matches("www."), "youtube.com" | "m.youtube.com" | "music.youtube.com" | "youtu.be") {
        return None;
    }
    let query = |k: &str| u.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned());
    let list = query("list")?;
    // YouTube Music's own lists (RDCLAK…) do have a page.
    let rest = list.strip_prefix("RD").filter(|r| !r.starts_with("CLAK"))?;
    let id = ["", "MM", "AMVM"]
        .iter()
        .filter_map(|kind| rest.strip_prefix(kind))
        .find(|id| is_id(id))
        .map(str::to_owned)
        .or_else(|| query("v"))
        .or_else(|| u.path_segments()?.next().map(str::to_owned))
        .filter(|id| is_id(id))?;
    Some(format!("https://www.youtube.com/watch?v={id}&list=RD{id}"))
}

/// Look at the video page. None when it doesn't settle the matter (private,
/// age-restricted, live, a robot check, a changed page...): ask yt-dlp.
pub async fn peek(ua: &str, id: &str) -> Option<MediaInfo> {
    let link = format!("https://www.youtube.com/watch?v={id}");
    let page = tokio::time::timeout(PATIENCE, fetch(ua, &link)).await.ok()??;
    parse(&page, id, &link)
}

async fn fetch(ua: &str, link: &str) -> Option<String> {
    let client = reqwest::Client::builder().user_agent(ua).connect_timeout(Duration::from_secs(5)).build().ok()?;
    let resp = client
        .get(link)
        .header(ACCEPT_LANGUAGE, "en-US,en;q=0.9")
        .header(ACCEPT_ENCODING, "gzip")
        // Without it, visitors from the EU get a consent page instead.
        .header(COOKIE, "SOCS=CAI")
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let body = crate::safety::read_limited(resp, MAX_PAGE as usize).await.ok()?;
    let mut page = Vec::new();
    if body.starts_with(&[0x1f, 0x8b]) {
        flate2::read::GzDecoder::new(&body[..]).take(MAX_PAGE).read_to_end(&mut page).ok()?;
    } else {
        page.extend_from_slice(&body);
    }
    Some(String::from_utf8_lossy(&page).into_owned())
}

fn parse(page: &str, id: &str, link: &str) -> Option<MediaInfo> {
    // `var ytInitialPlayerResponse = {…};` (the name also appears elsewhere).
    let player = page.match_indices("ytInitialPlayerResponse").find_map(|(at, name)| {
        let rest = page[at + name.len()..].trim_start().strip_prefix('=')?.trim_start();
        serde_json::Deserializer::from_str(rest).into_iter::<Value>().next()?.ok().filter(Value::is_object)
    })?;
    let details = &player["videoDetails"];
    if player["playabilityStatus"]["status"] != "OK"
        || details["videoId"] != id
        || details["isLive"] == true
        || details["isUpcoming"] == true
        || details["isPostLiveDvr"] == true
    {
        return None;
    }
    let streams = &player["streamingData"];
    let mut formats = Vec::new();
    for f in [&streams["formats"], &streams["adaptiveFormats"]].into_iter().filter_map(Value::as_array).flatten() {
        let full = |k: &str| f[k].as_array().is_some_and(|a| !a.is_empty());
        if full("drmFamilies") || full("licenseInfos") {
            return None;
        }
        // The same words yt-dlp uses, so both answers are read the same way.
        let video = f["mimeType"].as_str()?.starts_with("video/");
        let audio = !video || f["audioQuality"].is_string();
        let codec = |has: bool| if has { "yes" } else { "none" };
        let size = f["contentLength"].as_str().and_then(|s| s.parse::<u64>().ok());
        formats.push(json!({"height": f["height"], "vcodec": codec(video), "acodec": codec(audio), "filesize": size}));
    }
    let (qualities, audio_size) = qualities(&formats);
    if qualities.is_empty() {
        return None;
    }
    let thumbs = details["thumbnail"]["thumbnails"].as_array();
    Some(MediaInfo {
        kind: "video".into(),
        title: details["title"].as_str().filter(|t| !t.is_empty())?.into(),
        site: "Youtube".into(),
        url: link.into(),
        thumbnail: thumbs.and_then(|t| t.last()?["url"].as_str()).map(str::to_owned),
        duration: details["lengthSeconds"].as_str().and_then(|s| s.parse().ok()),
        qualities,
        audio_size,
        entries: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "abc_DEF-123";

    #[test]
    fn every_link_to_a_mix_opens_the_public_one() {
        let want = "https://www.youtube.com/watch?v=abc_DEF-123&list=RDabc_DEF-123";
        for l in [
            "https://www.youtube.com/playlist?list=RDMMabc_DEF-123",
            "https://www.youtube.com/playlist?list=RDabc_DEF-123",
            "https://music.youtube.com/playlist?list=RDAMVMabc_DEF-123",
            // Further on in the Mix.
            "https://www.youtube.com/watch?v=zzzzzzzzzzz&list=RDabc_DEF-123&index=4",
            // The list doesn't name a video.
            "https://www.youtube.com/watch?v=abc_DEF-123&list=RDMM&start_radio=1",
            "https://youtu.be/abc_DEF-123?list=RDEMxyz",
        ] {
            assert_eq!(mix(l).as_deref(), Some(want), "{l}");
        }
        for l in [
            "https://www.youtube.com/playlist?list=PL1",
            "https://www.youtube.com/playlist?list=RDCLAK5uy_abc_DEF-123",
            "https://www.youtube.com/playlist?list=RDEMxyz",
            "https://www.youtube.com/watch?v=abc_DEF-123",
            "https://notyoutube.com/playlist?list=RDabc_DEF-123",
        ] {
            assert_eq!(mix(l), None, "{l}");
        }
    }

    #[test]
    fn single_videos_are_recognised_and_playlists_are_not() {
        for l in [
            "https://www.youtube.com/watch?v=abc_DEF-123",
            "https://youtube.com/watch?t=5&v=abc_DEF-123&pp=x",
            "https://youtu.be/abc_DEF-123?si=xyz",
            "https://m.youtube.com/shorts/abc_DEF-123",
            "https://www.youtube.com/live/abc_DEF-123?feature=share",
        ] {
            assert_eq!(video_id(l).as_deref(), Some(ID), "{l}");
        }
        for l in [
            "https://www.youtube.com/watch?v=abc_DEF-123&list=PL1",
            "https://www.youtube.com/playlist?list=PL1",
            "https://www.youtube.com/@channel/videos",
            "https://www.youtube.com/watch?v=short",
            "https://notyoutube.com/watch?v=abc_DEF-123",
            "https://youtu.be/",
        ] {
            assert_eq!(video_id(l), None, "{l}");
        }
    }

    fn page(status: &str, extra: &str) -> String {
        format!(
            r#"<script>if(window.ytInitialPlayerResponse){{}}</script><script>var ytInitialPlayerResponse = {{"playabilityStatus":{{"status":"{status}"}},
            "videoDetails":{{"videoId":"{ID}","title":"A \"title\"; }}</b>","lengthSeconds":"61","thumbnail":{{"thumbnails":[{{"url":"s"}},{{"url":"big"}}]}}{extra}}},
            "streamingData":{{"formats":[{{"mimeType":"video/mp4","height":360,"audioQuality":"LOW","contentLength":"50"}}],
            "adaptiveFormats":[{{"mimeType":"video/mp4","height":1080,"contentLength":"900"}},{{"mimeType":"video/webm","height":1080,"contentLength":"700"}},
            {{"mimeType":"video/webm","height":720}},{{"mimeType":"audio/mp4","contentLength":"100","audioQuality":"MEDIUM"}}]}}}};var meta = 1;</script>"#
        )
    }

    #[test]
    fn a_video_page_gives_title_length_and_sizes() {
        let i = parse(&page("OK", ""), ID, "link").unwrap();
        assert_eq!((i.kind.as_str(), i.title.as_str(), i.url.as_str()), ("video", "A \"title\"; }</b>", "link"));
        assert_eq!((i.duration, i.thumbnail.as_deref(), i.audio_size), (Some(61.0), Some("big"), Some(100)));
        let q: Vec<_> = i.qualities.iter().map(|q| (q.height, q.size)).collect();
        assert_eq!(q, [(1080, Some(1000)), (720, None), (360, Some(50))]);
    }

    #[test]
    fn anything_unclear_is_left_to_yt_dlp() {
        assert!(parse(&page("LOGIN_REQUIRED", ""), ID, "l").is_none());
        assert!(parse(&page("OK", r#","isLive":true"#), ID, "l").is_none());
        assert!(parse(&page("OK", ""), "another-one", "l").is_none());
        assert!(parse("<html>Before you continue to YouTube</html>", ID, "l").is_none());
        assert!(parse("var ytInitialPlayerResponse = null;", ID, "l").is_none());
        assert!(parse("var ytInitialPlayerResponse = {\"cut", ID, "l").is_none());
    }

    #[test]
    fn preview_pictures_are_not_qualities() {
        let (q, audio) = qualities(&[
            json!({"height": 90, "vcodec": "none", "acodec": "none"}),
            json!({"height": 720, "vcodec": "avc1", "acodec": "none", "filesize": 5}),
            json!({"height": 480, "filesize": 3}),
        ]);
        assert_eq!(q.iter().map(|q| q.height).collect::<Vec<_>>(), [720, 480]);
        assert_eq!(audio, None);
    }

    /// Real pages: `ANYDL_LINKS="link link" cargo test --lib live -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "needs the internet"]
    async fn live() {
        for link in std::env::var("ANYDL_LINKS").unwrap_or_default().split_whitespace() {
            let t = std::time::Instant::now();
            let info = match video_id(link) {
                Some(id) => peek("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36", &id).await,
                None => None,
            };
            let what = info.map(|i| (i.title, i.duration, i.audio_size, i.qualities.iter().map(|q| (q.height, q.size)).collect::<Vec<_>>()));
            println!("{:.1}s {link} {what:?}", t.elapsed().as_secs_f32());
        }
    }
}
