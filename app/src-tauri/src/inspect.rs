//! "What is this link?" — feeds the Download File Info dialog.

use crate::jobs::{credentials_from, identities, Manager, CHROME_UA};
use anydl::{engine, media, resolve, scan};
use reqwest::header::{HeaderMap, HeaderValue, REFERER};
use serde::Serialize;
use std::path::PathBuf;

#[derive(Serialize, Default)]
pub struct LinkInfo {
    /// "file", "media", "playlist", "images", "files", "error", or "tools"
    /// (this page needs the programs in `needs` first)
    pub kind: String,
    pub url: String,
    pub title: String,
    /// Suggested file name (without folder).
    pub filename: String,
    pub size: Option<u64>,
    pub resumable: bool,
    pub category: String,
    pub site: String,
    pub thumbnail: Option<String>,
    pub duration: Option<f64>,
    pub qualities: Vec<media::Quality>,
    pub audio_size: Option<u64>,
    /// Playlist items.
    pub entries: Vec<media::Entry>,
    /// Images, or files found on a page.
    pub files: Vec<FoundFile>,
    /// Torrents: every file inside, and the saved .torrent.
    pub torrent_files: Vec<anydl::torrent::TorrentFile>,
    pub source: Option<String>,
    pub error: Option<String>,
    /// Tools to install before this link can be looked at.
    pub needs: Vec<&'static str>,
    /// Tools that might find more on this page.
    pub offer: Vec<&'static str>,
    /// The link is a web page, saved as it is (an .html file).
    pub page: bool,
}

#[derive(Serialize)]
pub struct FoundFile {
    pub url: String,
    pub name: String,
    pub category: String,
    /// The page itself, saved as an .html file.
    pub page: bool,
}

/// What to call a saved web page: its title, like a browser's Save as.
pub fn page_name(url: &str, title: Option<&str>) -> String {
    let base = title.map(anydl::probe::sanitize_filename).filter(|t| t != "download").unwrap_or_else(|| {
        let last = name_from_url(url);
        let stem = last.rsplit_once('.').map_or(last.as_str(), |(s, _)| s);
        match stem {
            "" | "download" => site_of(url),
            s => s.to_owned(),
        }
    });
    let base = if base.is_empty() { "page".to_owned() } else { base };
    // Leave room for the extension within the name limit.
    let base: String = base.chars().take(150).collect();
    format!("{}.html", base.trim_end_matches(['.', ' ']))
}

fn page_file(url: &str, title: Option<&str>) -> FoundFile {
    FoundFile { url: url.into(), name: page_name(url, title), category: "General".into(), page: true }
}

#[cfg(test)]
mod page_tests {
    use super::*;
    #[test]
    fn pages_are_named_like_a_browser_saves_them() {
        let url = "https://moodle.example.edu/login/index.php";
        assert_eq!(page_name(url, Some("Log in to the site | Example (Uni)")), "Log in to the site _ Example (Uni).html");
        assert_eq!(page_name(url, None), "index.html");
        assert_eq!(page_name("https://example.org/", None), "example.org.html");
        assert_eq!(page_name("https://example.org/a", Some("...")), "a.html");
        assert!(page_name(url, Some(&"x".repeat(400))).len() <= 160);
    }
}

pub fn category_for(name: &str) -> &'static str {
    // Without a dot there is no ending: a page at /zip or /music/mp3 isn't a file.
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "zip" | "rar" | "7z" | "gz" | "xz" | "tgz" | "bz2" | "tar" | "zst" | "iso" => "Compressed",
        "exe" | "msi" | "msix" | "appx" | "apk" | "dmg" | "pkg" | "deb" | "rpm" | "bat" => "Programs",
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" | "flv" | "wmv" | "ts" | "3gp" => "Video",
        "mp3" | "m4a" | "flac" | "wav" | "ogg" | "opus" | "aac" | "wma" => "Music",
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "epub" | "odt" | "csv" => "Documents",
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "avif" | "bmp" | "svg" | "heic" => "Images",
        _ => "General",
    }
}

pub fn name_from_url(u: &str) -> String {
    url::Url::parse(u)
        .ok()
        .and_then(|u| u.path_segments().and_then(|s| s.last().map(str::to_string)))
        .filter(|s| !s.is_empty())
        .map(|s| percent_decode(&s))
        .unwrap_or_else(|| "download".into())
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            // Not a slice of `s`: a letter of several bytes may follow.
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn site_of(u: &str) -> String {
    url::Url::parse(u).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string())).unwrap_or_default()
}

/// Plain headers (the page as Referer). Cookies travel separately, scoped
/// per destination by the cookie store.
pub fn headers_for(referer: Option<&str>) -> HeaderMap {
    let mut h = HeaderMap::new();
    if let Some(r) = referer.and_then(|r| HeaderValue::from_str(r).ok()) {
        h.insert(REFERER, r);
    }
    h
}

fn media_info(m: media::MediaInfo) -> LinkInfo {
    let ext = if m.kind == "audio" { "m4a" } else { "mp4" };
    LinkInfo {
        kind: if m.kind == "playlist" { "playlist".into() } else { "media".into() },
        filename: format!("{}.{ext}", anydl::probe::sanitize_filename(&m.title)),
        category: if m.kind == "audio" { "Music".into() } else { "Video".into() },
        size: m.qualities.first().and_then(|q| q.size).or(m.audio_size),
        resumable: true,
        url: m.url,
        title: m.title,
        site: m.site,
        thumbnail: m.thumbnail,
        duration: m.duration,
        qualities: m.qualities,
        audio_size: m.audio_size,
        entries: m.entries,
        ..Default::default()
    }
}

fn file_info(info: anydl::probe::ProbeInfo, url: &str) -> LinkInfo {
    LinkInfo {
        kind: "file".into(),
        // The link as given, not where it redirected: redirect targets
        // expire, and the original also gives the mirror list.
        url: info.origin.to_string(),
        title: info.filename.clone(),
        category: category_for(&info.filename).into(),
        resumable: info.ranges && info.validator().is_some(),
        filename: info.filename,
        size: info.total,
        site: site_of(url),
        ..Default::default()
    }
}

async fn torrent_info(m: &Manager, url: &str) -> LinkInfo {
    let t = match m.torrents().await {
        Ok(t) => t,
        Err(e) => return err(url, format!("{e:#}")),
    };
    let i = match t.inspect(url).await {
        Ok(i) => i,
        Err(e) => return err(url, format!("{e:#}")),
    };
    // Keep the .torrent: later starts don't need peers to send the file list.
    let dir = m.data_dir.join("torrents");
    let _ = std::fs::create_dir_all(&dir);
    let saved = dir.join(format!("{}.torrent", i.info_hash));
    let source = std::fs::write(&saved, &i.torrent_bytes).ok().map(|_| saved.display().to_string());
    // Sort it by its biggest file: a movie torrent goes to Video.
    let main = i.files.iter().max_by_key(|f| f.size).map(|f| f.path.clone()).unwrap_or_default();
    let category = category_for(&main);
    LinkInfo {
        kind: "torrent".into(),
        url: url.into(),
        filename: i.name.clone(),
        title: i.name,
        size: Some(i.total),
        resumable: true,
        category: if category == "General" { "General".into() } else { category.into() },
        site: "BitTorrent".into(),
        torrent_files: i.files,
        source,
        ..Default::default()
    }
}

fn err(url: &str, e: impl std::fmt::Display) -> LinkInfo {
    LinkInfo { kind: "error".into(), url: url.into(), error: Some(e.to_string()), ..Default::default() }
}

/// A download the browser had already started: it told us the name and size,
/// so there is nothing to look up. None for links that need a closer look
/// (torrents, video playlists, web pages).
pub fn from_browser(url: &str, filename: &str, size: Option<u64>) -> Option<LinkInfo> {
    let name = anydl::probe::sanitize_filename(filename);
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    if filename.is_empty() || matches!(ext.as_str(), "torrent" | "m3u8" | "mpd" | "htm" | "html") {
        return None;
    }
    Some(LinkInfo {
        kind: "file".into(),
        url: url.into(),
        category: category_for(&name).into(),
        filename: name,
        size,
        site: site_of(url),
        ..Default::default()
    })
}

/// Supply a local suggestion for ordinary file links. Dynamic pages and
/// manifests still need the resolver. Never use query paths as directories.
pub fn direct_hint(url: &str) -> Option<LinkInfo> {
    let u = url::Url::parse(url).ok()?;
    if !matches!(u.scheme(), "http" | "https") || resolve::is_media_site(url) || anydl::torrent::is_torrent(url) {
        return None;
    }
    let mut name = name_from_url(url);
    if category_for(&name) == "General" {
        let (_, file) = u.query_pairs().find(|(key, _)| matches!(key.as_ref(), "file" | "filename"))?;
        name = file.rsplit(['/', '\\']).next()?.to_owned();
    }
    if category_for(&name) == "General" { return None; }
    from_browser(url, &name, None)
}

#[cfg(test)]
mod direct_tests {
    use super::*;
    #[test]
    fn local_suggestions_do_not_fetch_files() {
        assert_eq!(direct_hint("https://example.org/a%20b.pdf").unwrap().filename, "a b.pdf");
        assert_eq!(direct_hint("https://example.org/download.php?file=CSVs%2Fx.zip").unwrap().filename, "x.zip");
        for url in ["https://example.org/index.php", "https://example.org/a.torrent", "https://youtube.com/video.mp4", "https://example.org/a.m3u8"] {
            assert!(direct_hint(url).is_none());
        }
    }
}

/// `without_tools`: the user chose to go on without installing the missing ones.
pub async fn inspect(
    m: &Manager,
    url: &str,
    referer: Option<&str>,
    cookies: Option<&PathBuf>,
    browser: Option<&str>,
    without_tools: bool,
) -> LinkInfo {
    let url = url.trim();
    if anydl::torrent::is_torrent(url) {
        return torrent_info(m, url).await;
    }
    let player = player_of(url, referer);
    let mo = media::MediaOpts {
        cookies: cookies.cloned(),
        user_agent: player.as_ref().and(browser.map(str::to_owned)),
        referer: player,
        ..Default::default()
    };
    let tools = m.tools();
    let needs = media::Tools::missing(tools.as_deref(), &anydl::toolkit::VIDEO);
    let ask = !without_tools && !needs.is_empty();
    let need_tools = || LinkInfo { kind: "tools".into(), url: url.into(), site: site_of(url), needs: needs.clone(), ..Default::default() };

    // Known video sites go straight to the media extractor.
    if resolve::is_media_site(url) {
        if ask {
            return need_tools();
        }
        // One request instead of yt-dlp's many; it still does the download.
        if let Some(id) = anydl::youtube::video_id(url).filter(|_| tools.is_some()) {
            if let Some(info) = anydl::youtube::peek(browser.unwrap_or(CHROME_UA), &id).await {
                return media_info(info);
            }
        }
        return match &tools {
            Some(t) => match media::inspect(t, &mo, url).await {
                Ok(info) => media_info(info),
                Err(e) if media::is_no_media(&e) => images_or_files(m, &mo, url, referer, cookies).await,
                Err(e) => err(url, short(&e)),
            },
            None => images_or_files(m, &mo, url, referer, cookies).await,
        };
    }

    let headers = headers_for(referer);
    let creds = credentials_from(cookies.map(|p| p.as_path()));
    // Two identities, like the command line: some servers send browsers a
    // "your download starts in 5 seconds" page but a plain client the file;
    // others only serve browsers. Prefer whichever gives a real file. With a
    // login, the browser goes first.
    let mut ids = identities(browser, &creds);
    if !creds.is_private() {
        ids.reverse();
    }
    let mut kind = None;
    let mut first_err = None;
    for (ua, creds) in &ids {
        let Ok(c) = engine::make_client(ua, None) else { continue };
        match resolve::resolve_auth(&c, url, &headers, creds, ua).await {
            Ok(k @ resolve::Kind::Direct(_)) => {
                kind = Some(k);
                break;
            }
            Ok(k) => {
                kind.get_or_insert(k);
            }
            Err(e) => {
                first_err.get_or_insert(e);
            }
        }
    }
    let Some(kind) = kind else {
        return err(url, first_err.map(|e| short(&e)).unwrap_or_else(|| "couldn't open the link".into()));
    };
    // A link that names a file (setup.exe, x.zip) but got a web page: a
    // download landing page. Find the same file on it and use that.
    if let resolve::Kind::Page(_) = &kind {
        let want = name_from_url(url);
        if !matches!(category_for(&want), "General" | "Video" | "Music" | "Images") {
            if let Ok(c) = engine::make_client(CHROME_UA, None) {
                if let Some((info, _)) = scan::same_file(&c, url, &headers, &creds, browser.unwrap_or(CHROME_UA)).await {
                    return file_info(info, url);
                }
            }
        }
    }
    match kind {
        resolve::Kind::Direct(info) => file_info(info, url),
        resolve::Kind::Stream(_) | resolve::Kind::Page(_) if ask => need_tools(),
        resolve::Kind::Stream(_) | resolve::Kind::Page(_) => match &tools {
            Some(t) => match media::inspect(t, &mo, url).await {
                // yt-dlp's generic extractor accepts any direct link; an
                // installer or archive is not a video.
                Ok(info) if info.site == "Generic" && !matches!(category_for(&name_from_url(url)), "General" | "Video" | "Music") => {
                    images_or_files(m, &mo, url, referer, cookies).await
                }
                Ok(info) => media_info(info),
                Err(e) if media::is_no_media(&e) => images_or_files(m, &mo, url, referer, cookies).await,
                Err(e) => err(url, short(&e)),
            },
            None => images_or_files(m, &mo, url, referer, cookies).await,
        },
        resolve::Kind::Torrent(_) | resolve::Kind::Magnet => torrent_info(m, url).await,
    }
}

/// The site to name as Referer for a video taken from a page: like browsers,
/// only its address without the path. None for a page looked at itself, and
/// for the big video sites, which don't need it.
pub fn player_of(url: &str, page: Option<&str>) -> Option<String> {
    let page = page.filter(|p| *p != url && !resolve::is_media_site(url))?;
    let origin = url::Url::parse(page).ok().filter(|p| matches!(p.scheme(), "http" | "https"))?.origin();
    Some(format!("{}/", origin.ascii_serialization()))
}

/// The button on a video led to a web page, or to pictures and files on it.
pub fn not_a_video(info: &LinkInfo) -> bool {
    info.page || info.kind == "images" || info.kind == "files"
}

/// Looks a YouTube video up for the download while its window is still open.
/// This takes yt-dlp several seconds. `login` is kept until it is done.
pub fn ahead(m: &Manager, url: &str, quality: Option<u32>, audio: Option<String>, login: std::sync::Arc<Option<tempfile::TempPath>>) {
    let Some(tools) = m.tools().filter(|t| media::Tools::missing(Some(t), &anydl::toolkit::VIDEO).is_empty()) else { return };
    if anydl::youtube::video_id(url).is_none() {
        return;
    }
    let mo = media::MediaOpts { cookies: login.as_ref().as_ref().map(|p| p.to_path_buf()), quality, audio, ..Default::default() };
    let url = url.to_owned();
    tokio::spawn(async move {
        tools.look_ahead(&mo, &url).await;
        drop(login);
    });
}

/// The video yt-dlp finds on a page. Ok(None): it says there is none.
pub async fn known(m: &Manager, url: &str, cookies: Option<&PathBuf>) -> anyhow::Result<Option<LinkInfo>> {
    let tools = m.tools().ok_or_else(|| anyhow::anyhow!("no tools"))?;
    anyhow::ensure!(tools.has("yt-dlp"), "no yt-dlp");
    let mo = media::MediaOpts { cookies: cookies.cloned(), ..Default::default() };
    match media::inspect(&tools, &mo, url).await {
        Ok(info) => Ok(Some(media_info(info))),
        Err(e) if media::is_no_media(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

pub fn no_video(url: &str) -> LinkInfo {
    err(url, "anydl couldn't find the video on this page. Let it play for a few seconds, then press Download this video again.")
}

/// How good a guess an address is, from its first bytes: the list of all
/// qualities, one quality (longer is better, ads are short), a plain file.
fn guess(url: &str, text: Option<&str>) -> (u8, u64) {
    let path = url.split(['?', '#']).next().unwrap_or(url).to_ascii_lowercase();
    match text.map(str::trim_start) {
        Some(t) if t.starts_with("#EXTM3U") => {
            if t.contains("#EXT-X-STREAM-INF") {
                return (3, 0);
            }
            let seconds: f64 = t
                .lines()
                .filter_map(|l| l.trim().strip_prefix("#EXTINF:"))
                .filter_map(|l| l.split(',').next()?.trim().parse::<f64>().ok())
                .sum();
            (2, seconds as u64)
        }
        Some(t) if t.contains("<MPD") => (3, 0),
        _ if path.ends_with(".m3u8") || path.ends_with(".mpd") => (1, 0),
        _ => (0, 0),
    }
}

/// The video a browser played on `page`, from the addresses it loaded
/// (`sniffed`, best guess first), named after the page. `playing` is the
/// address the video itself gave, if any: nothing is surer.
#[allow(clippy::too_many_arguments)]
pub async fn played(
    m: &Manager,
    playing: Option<&str>,
    sniffed: &[String],
    page: &str,
    cookies: Option<&PathBuf>,
    browser: Option<&str>,
    without_tools: bool,
    title: Option<&str>,
) -> Option<LinkInfo> {
    let creds = credentials_from(cookies.map(|p| p.as_path()));
    let client = anydl::auth::with_cookies(reqwest::Client::builder(), &creds)
        .user_agent(browser.unwrap_or(CHROME_UA))
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .ok()?;
    // Playlists are small: read them all at once to tell them apart.
    let looks = sniffed.iter().take(12).map(|u| {
        let ask = client.get(u).headers(headers_for(player_of(u, Some(page)).as_deref()));
        async move {
            let list = [".m3u8", ".mpd"].iter().any(|e| u.to_ascii_lowercase().contains(e));
            guess(u, if list { start_of(ask).await } else { None }.as_deref())
        }
    });
    let ranks = futures_util::future::join_all(looks).await;
    let mut order: Vec<_> = sniffed.iter().zip(ranks).collect();
    order.sort_by(|a, b| b.1.cmp(&a.1)); // equals stay in the extension's order
    let order = order.into_iter().map(|(u, _)| u.as_str()).filter(|u| Some(*u) != playing);
    for u in playing.into_iter().chain(order).take(4) {
        let referer = player_of(u, Some(page));
        let mut info = inspect(m, u, referer.as_deref().or(Some(page)), cookies, browser, without_tools).await;
        let media = info.kind == "file" && matches!(info.category.as_str(), "Video" | "Music");
        if info.kind == "tools" {
            return Some(info);
        }
        if !media && info.kind != "media" {
            continue;
        }
        if let Some(name) = title.map(anydl::probe::sanitize_filename).filter(|t| !t.is_empty() && t != "download") {
            let name: String = name.chars().take(150).collect();
            let ext = info.filename.rsplit_once('.').map_or("mp4", |(_, e)| e).to_owned();
            info.filename = format!("{}.{ext}", name.trim_end_matches(['.', ' ']));
            info.title = title.unwrap_or_default().trim().to_owned();
        }
        info.site = site_of(page);
        return Some(info);
    }
    None
}

/// The first 2 MB of a playlist.
async fn start_of(ask: reqwest::RequestBuilder) -> Option<String> {
    let mut r = ask.send().await.ok()?.error_for_status().ok()?;
    let mut body = Vec::new();
    while let Ok(Some(piece)) = r.chunk().await {
        body.extend_from_slice(&piece);
        if body.len() > 2 << 20 {
            break;
        }
    }
    Some(String::from_utf8_lossy(&body).into_owned())
}

#[cfg(test)]
mod player_tests {
    use super::*;

    #[test]
    fn names_the_player_only_for_what_it_plays() {
        let page = "https://player.example/stream/1?auto=1";
        assert_eq!(player_of("https://cdn.example/a.m3u8", Some(page)).as_deref(), Some("https://player.example/"));
        assert_eq!(player_of(page, Some(page)), None);
        assert_eq!(player_of("https://www.youtube.com/watch?v=abcdefghijk", Some(page)), None);
        assert_eq!(player_of("https://cdn.example/a.m3u8", None), None);
    }

    #[test]
    fn prefers_all_qualities_then_the_longest() {
        let all = guess("https://c/a.m3u8", Some("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nx.m3u8"));
        let long = guess("https://c/x.m3u8", Some("#EXTM3U\n#EXTINF:600.5,\na.ts\n#EXTINF:600,\nb.ts"));
        let ad = guess("https://c/ad.m3u8", Some("#EXTM3U\n#EXTINF:15,\na.ts"));
        let unread = guess("https://c/y.m3u8?t=1", None);
        let file = guess("https://c/trailer.mp4", None);
        assert!(all > long && long > ad && ad > unread && unread > file);
    }
}

/// No video/audio: images (gallery-dl), then files linked from the page.
async fn images_or_files(
    m: &Manager,
    mo: &media::MediaOpts,
    url: &str,
    referer: Option<&str>,
    cookies: Option<&PathBuf>,
) -> LinkInfo {
    let tools = m.tools();
    let offer = media::Tools::missing(tools.as_deref(), &anydl::toolkit::GALLERY);
    if let Some(t) = &tools {
        let imgs = media::gallery_urls(t, mo, url).await;
        if !imgs.is_empty() {
            return LinkInfo {
                kind: "images".into(),
                url: url.into(),
                title: format!("{} image(s) from {}", imgs.len(), site_of(url)),
                category: "Images".into(),
                site: site_of(url),
                thumbnail: imgs.first().cloned(),
                files: imgs
                    .into_iter()
                    .map(|u| FoundFile { name: name_from_url(&u), url: u, category: "Images".into(), page: false })
                    .collect(),
                ..Default::default()
            };
        }
    }
    // Read the page as the browser would: signed in, so a course page isn't
    // taken for the login page.
    let creds = credentials_from(cookies.map(|p| p.as_path()));
    let client = anydl::auth::with_cookies(reqwest::Client::builder(), &creds)
        .user_agent(CHROME_UA)
        .default_headers(headers_for(referer))
        .connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(60))
        .build();
    let client = match client {
        Ok(c) => c,
        Err(e) => return err(url, e),
    };
    match scan::scan_page(&client, url).await {
        Ok((found, title)) if !found.is_empty() => LinkInfo {
            kind: "files".into(),
            url: url.into(),
            title: format!("{} file(s) on {}", found.len(), site_of(url)),
            site: site_of(url),
            // The page itself comes first, unticked: some want it too.
            files: std::iter::once(page_file(url, title.as_deref()))
                .chain(found.into_iter().map(|f| {
                    let name = name_from_url(&f.url);
                    FoundFile { category: category_for(&name).into(), name, url: f.url, page: false }
                }))
                .collect(),
            offer,
            ..Default::default()
        },
        // Nothing else here: the page is the download, as in a browser's Save as.
        Ok((_, title)) => LinkInfo {
            kind: "file".into(),
            url: url.into(),
            title: title.clone().unwrap_or_default(),
            filename: page_name(url, title.as_deref()),
            category: "General".into(),
            site: site_of(url),
            page: true,
            offer,
            ..Default::default()
        },
        Err(e) => LinkInfo { offer, ..err(url, short(&e)) },
    }
}

fn short(e: &anyhow::Error) -> String {
    format!("{e:#}").lines().take(2).collect::<Vec<_>>().join(" — ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_names_with_any_letters() {
        assert_eq!(percent_decode("a%20b%2Fc"), "a b/c");
        assert_eq!(percent_decode("%E0%B6%85.mp4"), "\u{d85}.mp4");
        // A lone "%" before a letter of several bytes.
        for odd in ["100%\u{d85}", "%a\u{e9}", "%", "%4", "%zz"] {
            assert_eq!(percent_decode(odd), odd);
        }
    }

    #[test]
    fn only_a_real_ending_makes_a_file_type() {
        for word in ["bat", "zip", "mp3", "pdf", ""] {
            assert_eq!(category_for(word), "General", "{word}");
        }
        assert_eq!(category_for("setup.EXE"), "Programs");
        assert_eq!(category_for("a.tar.gz"), "Compressed");
    }

    /// The window can start downloads and open files, so nothing a site sends
    /// may ever run in it.
    #[test]
    fn the_window_runs_only_its_own_scripts() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let policy = config["app"]["security"]["csp"].as_str().expect("no content security policy");
        let rules: Vec<&str> = policy.split(';').map(str::trim).collect();
        for rule in ["default-src 'none'", "script-src 'self'", "connect-src ipc: http://ipc.localhost", "base-uri 'none'"] {
            assert!(rules.contains(&rule), "{rule} is missing in {policy}");
        }
        let page = include_str!("../../ui/index.html");
        assert!(!page.contains(" onclick=") && page.matches("<script").count() == 1);
    }
}
