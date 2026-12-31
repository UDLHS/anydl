//! Phase 2: video/audio sites and playlists.
//!
//! yt-dlp finds the real media streams (YouTube, Instagram, Facebook, X,
//! TikTok, Vimeo, Reddit, SoundCloud and ~1800 more), our segmented engine
//! downloads them, and ffmpeg merges video + audio or converts to MP3.
//! Streams yt-dlp can't hand over as plain HTTPS (HLS/DASH fragments) are
//! downloaded by yt-dlp itself with parallel fragments.

use crate::{engine, probe, safety};
use anyhow::{anyhow, bail, Context, Result};
use futures_util::StreamExt;
use indicatif::{HumanBytes, MultiProgress, ProgressBar};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, USER_AGENT};
use serde_json::Value;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::OnceCell,
};

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// "There is no video/audio/image here" — the caller tries the next method.
#[derive(Debug)]
pub struct NoMedia(pub String);
impl std::fmt::Display for NoMedia {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for NoMedia {}

pub fn is_no_media(e: &anyhow::Error) -> bool {
    e.downcast_ref::<NoMedia>().is_some()
}

/// yt-dlp messages that mean "nothing to download here" rather than a failure.
fn says_no_media(stderr: &str) -> bool {
    [
        "Unsupported URL", "No video", "no video", "No media", "no media", "There's no video",
        "does not contain any video", "No formats found", "no formats", "Unable to extract",
        "not a video", "only images", "No video formats",
    ]
    .iter()
    .any(|m| stderr.contains(m))
}

/// yt-dlp, gallery-dl, ffmpeg and Deno (needed by yt-dlp for YouTube), as
/// found on this PC. Any of them may be missing: see [`crate::toolkit`].
pub struct Tools {
    /// Empty when yt-dlp isn't installed.
    ytdlp: PathBuf,
    /// yt-dlp sits in one of anydl's own folders, so anydl may update it. A
    /// copy from PATH belongs to the user (pip, winget...) and is left alone.
    ytdlp_ours: bool,
    gallery_dl: Option<PathBuf>,
    ffmpeg_dir: Option<PathBuf>,
    deno: bool,
    path_env: OsString,
    /// Videos looked up a moment ago, for the downloads that follow.
    found: Mutex<Vec<Found>>,
}

/// What yt-dlp says about one video, or will say once it has finished.
struct Found {
    key: String,
    /// What it was asked to pick, if anything.
    asked: Option<MediaOpts>,
    at: Instant,
    answer: Arc<OnceCell<Value>>,
}

/// The links in an answer stop working after a while, on some sites soon.
const FRESH: Duration = Duration::from_secs(600);

impl Found {
    /// Would yt-dlp pick the same for `mo` as it did in `v`?
    fn fits(&self, mo: &MediaOpts, v: &Value) -> bool {
        let Some(asked) = &self.asked else { return false };
        if asked.format() == mo.format() {
            return true;
        }
        // 1080p was asked for and the best there is has 720p: right for 720p too.
        let height = v["requested_formats"][0]["height"].as_u64().or(v["height"].as_u64());
        let (Some(height), Some(want), None, None) = (height, mo.quality, &mo.audio, &asked.audio) else { return false };
        height <= want as u64 && want <= asked.quality.unwrap_or(u32::MAX)
    }
}

impl Tools {
    /// Look in $ANYDL_TOOLS, a `tools` folder next to the program, the folder
    /// anydl installs tools into, then PATH. Each program is
    /// looked up on its own. None when there is neither yt-dlp nor gallery-dl.
    pub fn find() -> Option<Tools> {
        let mut ours: Vec<PathBuf> = Vec::new();
        if let Some(d) = std::env::var_os("ANYDL_TOOLS").filter(|d| !d.is_empty()) {
            ours.extend(std::path::absolute(d));
        }
        if let Ok(me) = std::env::current_exe() {
            ours.extend(tool_folders(&me));
        }
        ours.extend(crate::toolkit::managed_dir());
        Tools::find_in(&ours, std::env::var_os("PATH").unwrap_or_default())
    }

    fn find_in(ours: &[PathBuf], path: OsString) -> Option<Tools> {
        let on_path: Vec<PathBuf> = std::env::split_paths(&path).filter(|d| d.is_absolute()).collect();
        let program = |name: &str| ours.iter().chain(&on_path).map(|d| d.join(exe(name))).find(|p| p.is_file());
        let ytdlp = program("yt-dlp");
        let gallery_dl = program("gallery-dl");
        if ytdlp.is_none() && gallery_dl.is_none() {
            return None;
        }
        let deno = program("deno");
        let ffmpeg_dir = ours
            .iter()
            .flat_map(|d| [d.join("ffmpeg"), d.clone()])
            .chain(on_path.iter().cloned())
            .find(|d| d.join(exe("ffmpeg")).is_file());
        let mut extra: Vec<PathBuf> = [&ytdlp, &deno].into_iter().flatten().filter_map(|p| p.parent().map(Path::to_path_buf)).collect();
        extra.extend(ffmpeg_dir.clone());
        extra.extend(on_path.iter().cloned());
        let ytdlp_ours = ytdlp.as_ref().is_some_and(|p| ours.iter().any(|d| p.parent() == Some(d.as_path())));
        Some(Tools {
            ytdlp: ytdlp.unwrap_or_default(),
            ytdlp_ours,
            gallery_dl,
            ffmpeg_dir,
            deno: deno.is_some(),
            path_env: std::env::join_paths(extra).unwrap_or(path),
            found: Default::default(),
        })
    }

    pub fn has(&self, id: &str) -> bool {
        match id {
            "yt-dlp" => !self.ytdlp.as_os_str().is_empty(),
            "gallery-dl" => self.gallery_dl.is_some(),
            "ffmpeg" => self.ffmpeg_dir.is_some(),
            "deno" => self.deno,
            _ => false,
        }
    }

    /// Which of these tools aren't installed.
    pub fn missing(found: Option<&Tools>, ids: &[&'static str]) -> Vec<&'static str> {
        ids.iter().copied().filter(|id| !found.is_some_and(|t| t.has(id))).collect()
    }

    pub fn can_update_ytdlp(&self) -> bool {
        self.ytdlp_ours
    }

    fn command(&self, program: &Path) -> Command {
        let mut c = Command::new(program);
        // Not where anydl was started: yt-dlp reads its settings from the current
        // folder too, and they can run programs. Any site can put a "yt-dlp.conf"
        // into Downloads, where opening a .torrent starts anydl.
        if let Some(home) = program.parent().filter(|d| d.is_absolute()) {
            c.current_dir(home);
        }
        c.env("PATH", &self.path_env).stdin(Stdio::null()).kill_on_drop(true);
        #[cfg(windows)]
        c.creation_flags(0x0800_0000); // no console window flashing
        c
    }

    fn ytdlp(&self, mo: &MediaOpts) -> Command {
        let mut c = self.command(&self.ytdlp);
        if let Some(b) = &mo.cookies_from_browser {
            c.arg("--cookies-from-browser").arg(b);
        }
        if let Some(f) = &mo.cookies {
            c.arg("--cookies").arg(f);
        }
        if let Some(r) = &mo.referer {
            c.arg("--referer").arg(r);
        }
        if let Some(u) = &mo.user_agent {
            c.arg("--user-agent").arg(u);
        }
        if let Some(d) = &self.ffmpeg_dir {
            c.arg("--ffmpeg-location").arg(d);
        }
        c
    }

    async fn json(&self, mo: &MediaOpts, args: &[&str], url: &str) -> Result<Value> {
        if !self.has("yt-dlp") {
            return Err(NoMedia("yt-dlp isn't installed".into()).into());
        }
        answer(self.ytdlp(mo).args(args).arg("--").arg(url).output().await)
    }

    /// Picks other formats from an answer, without asking the site again.
    async fn pick(&self, mo: &MediaOpts, args: &[&str], v: &Value) -> Result<Value> {
        let mut c = self.ytdlp(mo);
        c.args(args).args(["--load-info-json", "-"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = c.spawn().context("couldn't run yt-dlp")?;
        let mut stdin = child.stdin.take().context("couldn't run yt-dlp")?;
        let text = serde_json::to_vec(v)?;
        let write = async move {
            let _ = stdin.write_all(&text).await;
        };
        answer(tokio::join!(write, child.wait_with_output()).1)
    }

    fn found(&self) -> std::sync::MutexGuard<'_, Vec<Found>> {
        let mut all = self.found.lock().unwrap();
        all.retain(|f| f.at.elapsed() < FRESH);
        all
    }

    fn remember(&self, key: String, asked: Option<MediaOpts>, answer: Arc<OnceCell<Value>>) {
        let mut all = self.found();
        all.retain(|f| f.key != key);
        if all.len() >= 8 {
            all.remove(0);
        }
        all.push(Found { key, asked, at: Instant::now(), answer });
    }

    /// Looks a video up while the user is still choosing where to save it.
    /// The download then has the answer, or waits for this one.
    pub async fn look_ahead(&self, mo: &MediaOpts, url: &str) {
        let (key, format) = (key(mo, url), mo.format());
        if self.found().iter().any(|f| f.key == key) {
            return;
        }
        let args = one_video(&format);
        let cell = Arc::new(OnceCell::new());
        self.remember(key, Some(mo.clone()), cell.clone());
        if cell.get_or_try_init(|| self.json(mo, &args, url)).await.is_err() {
            self.found().retain(|f| !Arc::ptr_eq(&f.answer, &cell));
        }
    }

    /// One video with the formats to download, as fast as possible.
    async fn video(&self, mo: &MediaOpts, url: &str) -> Result<Value> {
        let format = mo.format();
        let args = one_video(&format);
        let key = key(mo, url);
        // Used once: after a failure, the next try gets new links.
        let found = {
            let mut all = self.found();
            all.iter().position(|f| f.key == key).map(|i| all.remove(i))
        };
        if let Some(f) = found {
            let mut asked = false;
            let v = f
                .answer
                .get_or_try_init(|| {
                    asked = true;
                    self.json(mo, &args, url)
                })
                .await?;
            if asked || f.fits(mo, v) {
                return Ok(v.clone());
            }
            if let Ok(v) = self.pick(mo, &args, v).await {
                return Ok(v);
            }
        }
        self.json(mo, &args, url).await
    }

    /// "2026.12.10", or None if yt-dlp won't run.
    pub async fn ytdlp_version(&self) -> Option<String> {
        if !self.has("yt-dlp") {
            return None;
        }
        let out = tokio::time::timeout(Duration::from_secs(15),self.command(&self.ytdlp).arg("--version").output()).await.ok()?.ok()?;
        let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (out.status.success() && !v.is_empty()).then_some(v)
    }

    /// Let yt-dlp replace itself with the newest release (sites change, and
    /// old copies stop working). Returns whether it changed, and the version.
    pub async fn update_ytdlp(&self) -> Result<(bool, String)> {
        let before = self.ytdlp_version().await.context("yt-dlp failed its pre-update version check")?;
        let dir=self.ytdlp.parent().context("missing tool folder")?;
        let backup= tempfile::NamedTempFile::new_in(dir)?.into_temp_path();
        std::fs::copy(&self.ytdlp,&backup).context("cannot back up yt-dlp")?;
        let result=self.run_update(&before).await;
        if result.is_err() && self.ytdlp_version().await.as_deref()!=Some(&before) {
            let path=backup.keep()?;
            std::fs::rename(&path,&self.ytdlp).with_context(||format!("unable to restore yt-dlp, backup saved in {}",path.display()))?;
        }
        result
    }

    async fn run_update(&self, before:&str)->Result<(bool,String)> {
        let out = tokio::time::timeout(Duration::from_secs(180), self.command(&self.ytdlp).arg("-U").output())
            .await
            .map_err(|_| anyhow!("yt-dlp update timed out"))?
            .context("couldn't run yt-dlp")?;
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        let after = self.ytdlp_version().await.context("yt-dlp failed its post-update version check")?;
        if !out.status.success() {
            let line = text.lines().filter(|l| l.contains("ERROR")).last().or(text.lines().last()).unwrap_or("update failed");
            bail!("{}", line.trim().trim_start_matches("ERROR:").trim());
        }
        Ok((after != before, after))
    }

    async fn ffmpeg(&self, args: &[OsString]) -> Result<()> {
        let dir = self.ffmpeg_dir.as_ref().ok_or_else(|| anyhow!("ffmpeg not found (needed to merge video and audio)"))?;
        let out = self
            .command(&dir.join(exe("ffmpeg")))
            .args(["-hide_banner", "-loglevel", "error", "-y"])
            .args(args)
            .output()
            .await
            .context("couldn't run ffmpeg")?;
        if !out.status.success() {
            bail!("ffmpeg failed: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        Ok(())
    }
}

/// The arguments for one video (no playlist) in `format`.
fn one_video(format: &str) -> [&str; 6] {
    // At the same resolution prefer MP4/M4A: plays in every player.
    ["-J", "--no-playlist", "-f", format, "-S", "res,ext:mp4:m4a"]
}

fn answer(out: std::io::Result<std::process::Output>) -> Result<Value> {
    let out = out.context("couldn't run yt-dlp")?;
    if !out.status.success() {
        let msg = ytdlp_error(&out.stderr);
        if says_no_media(&String::from_utf8_lossy(&out.stderr)) {
            return Err(NoMedia(msg).into());
        }
        bail!("{msg}");
    }
    serde_json::from_slice(&out.stdout).context("yt-dlp gave unreadable output")
}

/// The same video asked for in the same way, so also with the same login.
fn key(mo: &MediaOpts, url: &str) -> String {
    use sha2::Digest;
    let video = crate::youtube::video_id(url).unwrap_or_else(|| url.to_string());
    let login = mo.cookies.as_ref().map(|p| sha2::Sha256::digest(std::fs::read(p).unwrap_or_default()));
    format!("{:?}", (video, &mo.referer, &mo.user_agent, &mo.cookies_from_browser, login))
}

/// The `tools` folder next to the program. Folders above it only while anydl is
/// being developed (in Cargo's `target`): others may be able to write to those,
/// such as C:\\tools.
fn tool_folders(program: &Path) -> Vec<PathBuf> {
    let above = if program.components().any(|c| c.as_os_str() == "target") { 5 } else { 1 };
    program.ancestors().skip(1).take(above).map(|d| d.join("tools")).collect()
}

const OUTDATED: &str = " (yt-dlp may be out of date)";

/// The site probably changed and a newer yt-dlp would work.
pub fn looks_outdated(e: &anyhow::Error) -> bool {
    format!("{e:#}").contains(OUTDATED)
}

/// The most useful line of yt-dlp's error output.
fn ytdlp_error(stderr: &[u8]) -> String {
    let s = String::from_utf8_lossy(stderr);
    let line = s
        .lines()
        .filter(|l| l.contains("ERROR"))
        .last()
        .or_else(|| s.lines().filter(|l| !l.trim().is_empty()).last())
        .unwrap_or("yt-dlp failed");
    let line = line.trim().trim_start_matches("ERROR:").trim();
    // Drop yt-dlp's long advice ("Use --cookies ... See https://...").
    let cut = [" Use --cookies", " See  http", " See http", " Check if this post", " Confirm you are"]
        .iter()
        .filter_map(|m| line.find(m))
        .min()
        .unwrap_or(line.len());
    let line = line[..cut].trim();
    let needs_login = ["logged-in", "logged in", "authentication", "login", "Sign in", "cookies", "empty media response"]
        .iter()
        .any(|m| line.contains(m));
    // yt-dlp's own words when a site changed under it.
    let outdated = ["yt-dlp -U", "please report this issue", "Unable to extract", "nsig", "Signature extraction failed", "Failed to extract"]
        .iter()
        .any(|m| s.contains(m));
    if line.contains("Unsupported URL") {
        "no video or audio found on this page".into()
    } else if outdated && !needs_login {
        format!("{line}{OUTDATED}")
    } else if needs_login {
        format!("{line}\n  this site needs you logged in: add --cookies-from-browser edge (or firefox/brave/chrome), or --cookies cookies.txt")
    } else {
        line.to_string()
    }
}

#[derive(Clone, Debug, Default)]
pub struct MediaOpts {
    /// Single-file name chosen in the desktop dialog. Use the actual container extension.
    pub output_name: Option<String>,
    /// Max video height (1080, 720, ...). None = best.
    pub quality: Option<u32>,
    /// Audio only: "mp3", "m4a" or "best" (keep original format).
    pub audio: Option<String>,
    pub cookies_from_browser: Option<String>,
    pub cookies: Option<PathBuf>,
    /// Playlist items, e.g. "1-5,8".
    pub items: Option<String>,
    pub no_playlist: bool,
    pub info_only: bool,
    /// The page the media plays on, and the browser that played it. Many
    /// video servers only answer the player they belong to.
    pub referer: Option<String>,
    pub user_agent: Option<String>,
}

impl MediaOpts {
    fn format(&self) -> String {
        if self.audio.is_some() {
            "ba/b".into()
        } else if let Some(h) = self.quality {
            // "<=?" also takes streams that don't say their height.
            format!("bv*[height<={h}]+ba/b[height<={h}]/bv*[height<=?{h}]+ba/b[height<=?{h}]/wv*+ba/w")
        } else {
            "bv*+ba/b".into()
        }
    }
}

/// Everything a media download needs.
pub struct Ctx<'a> {
    pub tools: &'a Tools,
    pub mo: &'a MediaOpts,
    pub opts: &'a engine::Options,
    pub global: &'a engine::Global,
    pub dir: &'a Path,
    pub mp: &'a MultiProgress,
    pub jobs: usize,
}

/// A page link: video/audio first (yt-dlp), then images/galleries
/// (gallery-dl). Returns a [`NoMedia`] error if neither finds anything.
pub async fn handle(ctx: &Ctx<'_>, url: &str, pb: &ProgressBar) -> Result<()> {
    match videos(ctx, url, pb).await {
        Err(e) if is_no_media(&e) && ctx.tools.gallery_dl.is_some() => {
            pb.set_message("no video here; looking for images...");
            gallery(ctx, url, pb).await
        }
        r => r,
    }
}

/// Images and galleries (Instagram photos, X images, TikTok slideshows,
/// Pinterest, Reddit galleries, Imgur, ...) via gallery-dl.
async fn gallery(ctx: &Ctx<'_>, url: &str, pb: &ProgressBar) -> Result<()> {
    let gdl = ctx.tools.gallery_dl.as_ref().ok_or_else(|| NoMedia("gallery-dl not installed".into()))?;
    let mut c = ctx.tools.command(gdl);
    if let Some(b) = &ctx.mo.cookies_from_browser {
        c.arg("--cookies-from-browser").arg(b);
    }
    if let Some(f) = &ctx.mo.cookies {
        c.arg("--cookies").arg(f);
    }
    if ctx.mo.info_only {
        c.arg("--get-urls");
    } else {
        // Files go to <dir>\<site>\<user or album>\...
        c.arg("--destination").arg(ctx.dir);
    }
    let mut child = c
        .arg("--")
        .arg(url)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("couldn't run gallery-dl")?;
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let (mut got, mut skipped) = (0usize, 0usize);
    let mut first: Option<String> = None;
    while let Ok(Some(line)) = lines.next_line().await {
        let line = line.trim().to_string();
        if line.is_empty() {
            continue;
        }
        if ctx.mo.info_only {
            engine::say(pb, format!("    {line}"));
            got += 1;
        } else if let Some(p) = line.strip_prefix("# ") {
            skipped += 1; // already downloaded earlier
            first.get_or_insert(p.to_string());
        } else {
            got += 1;
            safety::mark_from_internet(Path::new(&line), url);
            pb.set_message(format!("image {got}: {}", Path::new(&line).file_name().unwrap_or_default().to_string_lossy()));
            first.get_or_insert(line);
        }
    }
    let out = child.wait_with_output().await?;
    let err = String::from_utf8_lossy(&out.stderr);
    if got + skipped == 0 {
        if err.contains("Unsupported URL") || err.contains("No suitable extractor") || out.status.success() {
            return Err(NoMedia("no video, audio or images found".into()).into());
        }
        let line = err
            .lines()
            .filter(|l| l.contains("[error]") || l.contains("error"))
            .last()
            .unwrap_or("gallery-dl failed")
            .trim()
            .to_string();
        if ["401", "403", "login", "cookies", "authorization", "Authentication"].iter().any(|m| line.contains(m)) {
            bail!("{line}\n  this site needs you logged in: add --cookies-from-browser edge (or firefox/brave/chrome)");
        }
        bail!("{line}");
    }
    if !ctx.mo.info_only {
        let folder = first
            .as_deref()
            .and_then(|p| Path::new(p).parent())
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| ctx.dir.display().to_string());
        let note = if skipped > 0 { format!(", {skipped} already had") } else { String::new() };
        engine::say(pb, format!("  saved {got} image/file(s) in {folder}{note}"));
    }
    pb.finish_and_clear();
    Ok(())
}

async fn videos(ctx: &Ctx<'_>, url: &str, pb: &ProgressBar) -> Result<()> {
    pb.set_message("looking for media...");
    let fmt = ctx.mo.format();
    let mut args = vec!["-J", "--flat-playlist", "-f", fmt.as_str(), "-S", "res,ext:mp4:m4a"];
    args.push(if ctx.mo.no_playlist { "--no-playlist" } else { "--yes-playlist" });
    let mix = crate::youtube::mix(url).filter(|_| !ctx.mo.no_playlist);
    if let Some(items) = ctx.mo.items.as_deref().or(mix.as_ref().map(|_| crate::youtube::MIX_ITEMS)) {
        args.extend(["--playlist-items", items]);
    }
    let url = mix.as_deref().unwrap_or(url);
    let v = ctx.tools.json(ctx.mo, &args, url).await?;

    match v["_type"].as_str() {
        Some("playlist") | Some("multi_video") => playlist(ctx, &v, pb).await,
        // A pointer to another page (e.g. a share link): resolve it fully.
        Some("url") | Some("url_transparent") => {
            let target = v["url"].as_str().unwrap_or(url).to_string();
            single(ctx, &target, pb).await.map(|_| ())
        }
        _ => download_info(ctx, &v, url, pb).await.map(|_| ()),
    }
}

/// One video or track (no playlist), with the quality in `ctx.mo`.
/// Returns the saved file.
pub async fn download_one(ctx: &Ctx<'_>, url: &str, pb: &ProgressBar) -> Result<PathBuf> {
    single(ctx, url, pb).await
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Quality {
    pub height: u32,
    /// Approximate size with audio, if the site says.
    pub size: Option<u64>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Entry {
    pub title: String,
    pub url: String,
    /// Seconds, when the site lists it.
    pub duration: Option<f64>,
}

/// What's behind a media link, for the "Download File Info" dialog.
#[derive(Debug, Clone, serde::Serialize)]
pub struct MediaInfo {
    /// "video", "audio" or "playlist".
    pub kind: String,
    pub title: String,
    pub site: String,
    pub url: String,
    pub thumbnail: Option<String>,
    pub duration: Option<f64>,
    /// Best first.
    pub qualities: Vec<Quality>,
    pub audio_size: Option<u64>,
    pub entries: Vec<Entry>,
}

/// The heights on offer (best first) with their sizes, and the audio's size,
/// from formats as yt-dlp describes them.
pub(crate) fn qualities(formats: &[Value]) -> (Vec<Quality>, Option<u64>) {
    let size = |f: &Value| f["filesize"].as_u64().or(f["filesize_approx"].as_u64());
    // Preview pictures (storyboards) have a height too, but say "none".
    let is_video = |f: &Value| f["vcodec"].as_str().map_or(f["height"].is_u64(), |c| c != "none");
    let audio_size = formats
        .iter()
        .filter(|f| f["vcodec"].as_str() == Some("none") && f["acodec"].as_str().is_some_and(|c| c != "none"))
        .filter_map(size)
        .max();
    let mut by_height: std::collections::BTreeMap<u32, Option<u64>> = Default::default();
    for f in formats.iter().filter(|f| is_video(f)) {
        let Some(h) = f["height"].as_u64() else { continue };
        let sz = size(f).map(|s| {
            // Video-only streams get the audio added on.
            if f["acodec"].as_str() == Some("none") { s + audio_size.unwrap_or(0) } else { s }
        });
        let e = by_height.entry(h as u32).or_insert(None);
        *e = match (*e, sz) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
    }
    let qualities = by_height.into_iter().rev().map(|(height, size)| Quality { height, size }).collect();
    (qualities, audio_size)
}

/// Look at a media link without downloading. A [`NoMedia`] error means
/// there's no video or audio (try images or the page's files next).
pub async fn inspect(tools: &Tools, mo: &MediaOpts, url: &str) -> Result<MediaInfo> {
    let mix = crate::youtube::mix(url);
    let mut args = vec!["-J", "--flat-playlist", "--yes-playlist"];
    if mix.is_some() {
        args.extend(["--playlist-items", crate::youtube::MIX_ITEMS]);
    }
    let mut url = mix.unwrap_or_else(|| url.to_string());
    for _ in 0..3 {
        // Already being looked up for the download: don't ask twice.
        let ahead = tools.found().iter().find(|f| f.key == key(mo, &url)).map(|f| f.answer.clone());
        let v = match ahead {
            Some(a) => a.get_or_try_init(|| tools.json(mo, &args, &url)).await?.clone(),
            None => tools.json(mo, &args, &url).await?,
        };
        let s = |k: &str| v[k].as_str().map(str::to_string);
        match v["_type"].as_str() {
            Some("url") | Some("url_transparent") => {
                url = s("url").unwrap_or(url);
                continue;
            }
            Some("playlist") | Some("multi_video") => {
                let mut seen = std::collections::HashSet::new();
                let entries: Vec<Entry> = v["entries"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|e| {
                        let u = e["url"].as_str().or(e["webpage_url"].as_str())?.to_string();
                        seen.insert(u.clone()).then(|| Entry {
                            title: e["title"].as_str().unwrap_or(&u).to_string(),
                            duration: e["duration"].as_f64(),
                            url: u,
                        })
                    })
                    .collect();
                if entries.len() == 1 {
                    url = entries[0].url.clone();
                    continue;
                }
                let thumb = v["thumbnails"].as_array().and_then(|t| t.last()).and_then(|t| t["url"].as_str());
                return Ok(MediaInfo {
                    kind: "playlist".into(),
                    title: s("title").unwrap_or_else(|| "Playlist".into()),
                    site: s("extractor_key").unwrap_or_default(),
                    url: s("webpage_url").unwrap_or(url),
                    thumbnail: thumb.map(str::to_string),
                    duration: None,
                    qualities: vec![],
                    audio_size: None,
                    entries,
                });
            }
            _ => {}
        }
        // yt-dlp's guess for any link that isn't HTML: "could be a video".
        // With no media type or extension behind it, it isn't one.
        if v["direct"].as_bool() == Some(true) && v["ext"].as_str() == Some("unknown_video") {
            return Err(NoMedia(format!("{url} is not a video or audio file")).into());
        }
        if v["_has_drm"].as_bool() == Some(true) {
            bail!("this media is DRM-protected (copy protection); anydl doesn't break DRM");
        }
        let formats = v["formats"].as_array().cloned().unwrap_or_default();
        let (qualities, audio_size) = qualities(&formats);
        // A stream in one quality often doesn't say its codecs; `video_ext` is
        // yt-dlp's own verdict then.
        let video = match v["vcodec"].as_str() {
            Some(c) => c != "none",
            None => v["video_ext"].as_str().is_some_and(|e| e != "none"),
        };
        let kind = if qualities.is_empty() && !video { "audio" } else { "video" };
        let link = s("webpage_url").unwrap_or(url);
        let known = key(mo, &link);
        if !tools.found().iter().any(|f| f.key == known) {
            tools.remember(known, None, Arc::new(OnceCell::new_with(Some(v.clone()))));
        }
        return Ok(MediaInfo {
            kind: kind.into(),
            title: s("title").unwrap_or_else(|| "video".into()),
            site: s("extractor_key").unwrap_or_default(),
            url: link,
            thumbnail: s("thumbnail"),
            duration: v["duration"].as_f64(),
            qualities,
            audio_size: audio_size.or(v["filesize"].as_u64()),
            entries: vec![],
        });
    }
    bail!("too many redirects between pages")
}

/// Images/files gallery-dl would download from a link (empty if none).
pub async fn gallery_urls(tools: &Tools, mo: &MediaOpts, url: &str) -> Vec<String> {
    let Some(gdl) = &tools.gallery_dl else { return vec![] };
    let mut c = tools.command(gdl);
    if let Some(b) = &mo.cookies_from_browser {
        c.arg("--cookies-from-browser").arg(b);
    }
    if let Some(f) = &mo.cookies {
        c.arg("--cookies").arg(f);
    }
    let run = c.args(["--get-urls", "--range", "1-200", "--"]).arg(url).output();
    match tokio::time::timeout(Duration::from_secs(60), run).await {
        Ok(Ok(out)) => String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| l.starts_with("http"))
            .map(str::to_string)
            .collect(),
        _ => vec![],
    }
}

/// Images and galleries for the app: returns the folder they went to.
pub async fn download_gallery(ctx: &Ctx<'_>, url: &str, pb: &ProgressBar) -> Result<PathBuf> {
    if let Some(l) = &ctx.opts.live {
        l.set_stage("Downloading images");
    }
    gallery(ctx, url, pb).await?;
    Ok(ctx.dir.to_path_buf())
}

async fn playlist(ctx: &Ctx<'_>, v: &Value, pb: &ProgressBar) -> Result<()> {
    let title = v["title"].as_str().unwrap_or("playlist");
    let mut seen = std::collections::HashSet::new();
    let entries: Vec<(String, String)> = v["entries"]
        .as_array()
        .map(|a| {
            a.iter()
                // Pages often embed the same video twice (e.g. two <source>s).
                .filter(|e| seen.insert(e["url"].as_str().or(e["webpage_url"].as_str()).unwrap_or("").to_string()))
                .filter_map(|e| {
                    let u = e["url"].as_str().or(e["webpage_url"].as_str())?;
                    let t = e["title"].as_str().unwrap_or(u);
                    Some((t.to_string(), u.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    let n = entries.len();
    if n == 1 && !ctx.mo.info_only {
        return single(ctx, &entries[0].1, pb).await.map(|_| ());
    }
    engine::say(pb, format!("  playlist: {title}  ({n} items)"));
    if ctx.mo.info_only {
        for (i, (t, _)) in entries.iter().enumerate() {
            engine::say(pb, format!("    {:>3}. {t}", i + 1));
        }
        pb.finish_and_clear();
        return Ok(());
    }
    pb.finish_and_clear();

    // Playlist folder, like "Downloads\My Playlist\".
    let folder = ctx.dir.join(probe::sanitize_filename(title));
    let sub = Ctx { dir: &folder, ..*ctx };
    let results: Vec<Result<()>> = futures_util::stream::iter(entries.iter().enumerate())
        .map(|(i, (t, u))| {
            let sub = &sub;
            async move {
                let pb = sub.mp.add(ProgressBar::new_spinner());
                pb.set_prefix(format!("{:>3}/{n}", i + 1));
                engine::say(&pb, format!("  [{}/{n}] {t}", i + 1));
                let r = single(sub, u, &pb).await.map(|_| ());
                if let Err(e) = &r {
                    engine::say(&pb, format!("  [{}/{n}] error: {e:#}", i + 1));
                    pb.abandon();
                }
                r
            }
        })
        .buffer_unordered(ctx.jobs.max(1))
        .collect()
        .await;
    let failed = results.iter().filter(|r| r.is_err()).count();
    engine::say(
        pb,
        format!("  playlist done: {} of {n} saved in {}", n - failed, folder.display()),
    );
    if failed > 0 {
        bail!("{failed} of {n} playlist items failed");
    }
    Ok(())
}

async fn single(ctx: &Ctx<'_>, url: &str, pb: &ProgressBar) -> Result<PathBuf> {
    pb.set_message("reading video info...");
    if let Some(l) = &ctx.opts.live {
        l.set_stage("Reading video info");
    }
    let look = ctx.tools.video(ctx.mo, url);
    tokio::pin!(look);
    let start = Instant::now();
    let v = loop {
        tokio::select! {
            v = &mut look => break v?,
            _ = tokio::time::sleep(Duration::from_millis(100)) => {}
        }
        if let Some(l) = &ctx.opts.live {
            if l.cancelled() {
                return Err(engine::Paused.into());
            }
            if start.elapsed() > Duration::from_secs(12) {
                l.set_stage("Reading video info (the site is slow to answer)");
            }
        }
    };
    download_info(ctx, &v, url, pb).await
}

fn header_map(v: &Value) -> HeaderMap {
    let mut h = HeaderMap::new();
    if let Some(obj) = v.as_object() {
        for (k, val) in obj {
            if let (Ok(name), Some(Ok(value))) =
                (HeaderName::from_bytes(k.as_bytes()), val.as_str().map(HeaderValue::from_str))
            {
                h.insert(name, value);
            }
        }
    }
    h
}

/// A name that doesn't exist yet: "x.mp4", "x (1).mp4", ...
fn free_path(dir: &Path, name: &str) -> PathBuf {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    let mut p = dir.join(name);
    let mut i = 1;
    while p.exists() {
        p = dir.join(format!("{stem} ({i}){ext}"));
        i += 1;
    }
    p
}

async fn download_info(ctx: &Ctx<'_>, v: &Value, page_url: &str, pb: &ProgressBar) -> Result<PathBuf> {
    let stage = |s: String| {
        if let Some(l) = &ctx.opts.live {
            l.set_stage(s);
        }
    };
    // A bare stream is called "master" or "index"; the dialog knew better.
    let chosen = ctx.mo.output_name.as_deref().filter(|_| v["extractor_key"].as_str() == Some("Generic"));
    let title = chosen
        .and_then(|name| Path::new(name).file_stem())
        .and_then(|stem| stem.to_str())
        .or(v["title"].as_str())
        .unwrap_or("video");
    let parts: Vec<Value> = match v["requested_formats"].as_array() {
        Some(rf) if !rf.is_empty() => rf.clone(),
        _ => vec![v.clone()],
    };
    if v["_has_drm"].as_bool() == Some(true) || parts.iter().any(|p| p["has_drm"].as_bool() == Some(true)) {
        bail!("this media is DRM-protected (copy protection); anydl doesn't break DRM");
    }

    let describe = |p: &Value| {
        let res = p["resolution"].as_str().unwrap_or("?");
        let codec = if p["vcodec"].as_str().unwrap_or("none") != "none" {
            p["vcodec"].as_str().unwrap_or("")
        } else {
            p["acodec"].as_str().unwrap_or("")
        };
        let size = p["filesize"].as_u64().or(p["filesize_approx"].as_u64());
        format!(
            "{} {} {} {}",
            p["format_id"].as_str().unwrap_or("?"),
            res,
            codec.split('.').next().unwrap_or(codec),
            size.map(|s| HumanBytes(s).to_string()).unwrap_or_default()
        )
    };
    engine::say(
        pb,
        format!(
            "  {}  [{}]  via {}",
            title,
            parts.iter().map(describe).collect::<Vec<_>>().join(" + "),
            v["extractor_key"].as_str().unwrap_or("?")
        ),
    );
    if ctx.mo.info_only {
        pb.finish_and_clear();
        return Ok(PathBuf::new());
    }

    std::fs::create_dir_all(ctx.dir).with_context(|| format!("can't create {}", ctx.dir.display()))?;
    let base = probe::sanitize_filename(ctx.mo.output_name.as_deref()
        .and_then(|name| Path::new(name).file_stem())
        .and_then(|stem| stem.to_str()).unwrap_or(title));
    let id = probe::sanitize_filename(v["id"].as_str().unwrap_or("x"));
    let webpage = v["webpage_url"].as_str().unwrap_or(page_url);

    let mut files: Vec<PathBuf> = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        let what = if p["vcodec"].as_str().unwrap_or("none") != "none" { "video" } else { "audio" };
        stage(if parts.len() > 1 {
            format!("Downloading {what} ({} of {})", i + 1, parts.len())
        } else {
            format!("Downloading {what}")
        });
        let proto = p["protocol"].as_str().unwrap_or("https");
        let ext = safety::media_ext(p["ext"].as_str().unwrap_or_default(), "bin");
        let fid = probe::sanitize_filename(p["format_id"].as_str().unwrap_or("x"));
        let part_name = format!("{id}.f{fid}.{ext}.anydl-media");
        let path = if (proto == "https" || proto == "http") && p["url"].is_string() {
            match download_http(ctx, p, &part_name, pb).await {
                Ok(path) => path,
                Err(e) if engine::is_paused(&e) => return Err(e),
                // The site refused our engine (special tokens, IP binding...):
                // let yt-dlp fetch this stream itself.
                Err(e) => {
                    engine::say(pb, format!("  fast download refused ({e:#}); using yt-dlp for this stream"));
                    ytdlp_download(ctx, webpage, &fid, &part_name, pb).await?
                }
            }
        } else {
            ytdlp_download(ctx, webpage, &fid, &part_name, pb).await?
        };
        files.push(path);
    }

    // A page can call its "video" anything, also "bat".
    let src_ext = safety::media_ext(parts.last().and_then(|p| p["ext"].as_str()).unwrap_or_default(), "m4a");
    let final_ext = match ctx.mo.audio.as_deref() {
        Some("mp3") => "mp3",
        Some("m4a") => "m4a",
        Some(_) => src_ext,
        None => safety::media_ext(v["ext"].as_str().unwrap_or("mkv"), "mp4"),
    };
    let out = free_path(ctx.dir, &format!("{base}.{final_ext}"));
    pb.set_message("finishing...");
    stage(if files.len() == 2 { "Merging video and audio".into() } else if ctx.mo.audio.is_some() { "Converting audio".into() } else { "Finishing".into() });

    let o = |p: &Path| p.as_os_str().to_owned();
    let s = |x: &str| OsString::from(x);
    let meta = OsString::from(format!("title={title}"));
    match (files.len(), ctx.mo.audio.as_deref()) {
        (2, _) => {
            ctx.tools
                .ffmpeg(&[
                    s("-i"), o(&files[0]), s("-i"), o(&files[1]),
                    s("-map"), s("0"), s("-map"), s("1"), s("-c"), s("copy"),
                    s("-metadata"), meta, o(&out),
                ])
                .await?
        }
        (1, Some("mp3")) if src_ext != "mp3" => {
            ctx.tools
                .ffmpeg(&[
                    s("-i"), o(&files[0]), s("-vn"), s("-c:a"), s("libmp3lame"), s("-q:a"), s("0"),
                    s("-metadata"), meta, o(&out),
                ])
                .await?
        }
        (1, Some("m4a")) if src_ext != "m4a" => {
            ctx.tools
                .ffmpeg(&[
                    s("-i"), o(&files[0]), s("-vn"), s("-c:a"), s("aac"), s("-b:a"), s("192k"),
                    s("-metadata"), meta, o(&out),
                ])
                .await?
        }
        _ => std::fs::rename(&files[0], &out).context("couldn't rename the finished file")?,
    }
    safety::mark_from_internet(&out, webpage);
    for f in &files {
        let _ = std::fs::remove_file(f);
    }
    let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
    engine::say(pb, format!("  saved {}  ({})", out.display(), HumanBytes(size)));
    pb.finish_and_clear();
    Ok(out)
}

/// Plain HTTPS stream: our segmented engine, with the headers the site expects.
async fn download_http(ctx: &Ctx<'_>, p: &Value, part_name: &str, pb: &ProgressBar) -> Result<PathBuf> {
    let url = p["url"].as_str().unwrap_or_default();
    let mut headers = header_map(&p["http_headers"]);
    // Each cookie keeps its own domain and path; the store decides per request.
    let parsed = url::Url::parse(url).context("bad media link")?;
    let creds = crate::auth::Credentials::take_from(&mut headers)
        .merge(&p["cookies"].as_str().map(|c| crate::auth::Credentials::from_set_cookie_list(c, &parsed)).unwrap_or_default());
    let ua = headers
        .get(USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or(&ctx.opts.user_agent)
        .to_string();
    let client = engine::make_client(&ua, None)?;
    let info = probe::probe_auth(&client, url, &headers, &creds, &ua).await?;
    let mut opts = ctx.opts.clone();
    opts.user_agent = ua;
    opts.headers = headers;
    opts.credentials = creds;
    if let Some(c) = p["downloader_options"]["http_chunk_size"].as_u64() {
        opts.max_chunk = c;
    }
    let out = engine::download(&client, &info, ctx.dir, Some(part_name), &opts, ctx.global, pb).await?;
    Ok(out.path)
}

/// HLS/DASH fragments: let yt-dlp fetch them, 8 fragments at a time.
async fn ytdlp_download(ctx: &Ctx<'_>, page: &str, fid: &str, part_name: &str, pb: &ProgressBar) -> Result<PathBuf> {
    let out = ctx.dir.join(part_name);
    let mut child = ctx
        .tools
        .ytdlp(ctx.mo)
        .args(["-f", fid, "--no-playlist", "-N", "8", "--newline", "--quiet", "--progress", "--no-part"])
        .args([
            "--progress-template",
            "download:%(progress.downloaded_bytes)s %(progress.total_bytes,progress.total_bytes_estimate)s %(progress.speed)s",
        ])
        .arg("-o")
        // "%" starts a placeholder there.
        .arg(out.to_string_lossy().replace('%', "%%"))
        .arg("--")
        .arg(page)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("couldn't run yt-dlp")?;
    let stdout = child.stdout.take().unwrap();
    let mut lines = BufReader::new(stdout).lines();
    pb.set_message("downloading stream (yt-dlp)");
    let live = ctx.opts.live.clone();
    let mut tick = tokio::time::interval(std::time::Duration::from_millis(300));
    loop {
        tokio::select! {
            line = lines.next_line() => {
                let Ok(Some(line)) = line else { break };
                // "<downloaded> <total> <speed>", "NA" where unknown.
                let n: Vec<f64> = line.split_whitespace().map(|x| x.parse().unwrap_or(0.0)).collect();
                if let [done, total, speed] = n[..] {
                    pb.set_message(format!("stream: {} of {}  {}/s", HumanBytes(done as u64), HumanBytes(total as u64), HumanBytes(speed as u64)));
                    if let Some(l) = &live {
                        use std::sync::atomic::Ordering::SeqCst;
                        l.total.store(total as u64, SeqCst);
                        l.done.store(done as u64, SeqCst);
                        l.speed.store(speed as u64, SeqCst);
                        l.conns.store(8, SeqCst);
                        *l.segs.lock().unwrap() = vec![[0, total as u64, done as u64]];
                    }
                }
            }
            _ = tick.tick() => {
                if live.as_ref().is_some_and(|l| l.cancelled()) {
                    let _ = child.kill().await;
                    return Err(engine::Paused.into());
                }
            }
        }
    }
    let res = child.wait_with_output().await?;
    if !res.status.success() {
        bail!("{}", ytdlp_error(&res.stderr));
    }
    if !out.exists() {
        bail!("yt-dlp finished but no file appeared");
    }
    Ok(out)
}

#[cfg(all(test, windows))]
mod update_tests {
    use super::{exe, MediaOpts, Tools};

    /// A stand-in yt-dlp in a throwaway folder (never the real tools): `-U`
    /// replaces it with a broken copy and fails, as an interrupted update would.
    #[tokio::test]
    async fn failed_update_restores_the_previous_ytdlp() {
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("yt-dlp.cmd");
        std::fs::write(dir.path().join("broken.txt"), "this is not a program\r\n").unwrap();
        let script = "@echo off\r\nif \"%1\"==\"--version\" (echo 2026.01.01& exit /b 0)\r\ncopy /y \"%~dp0broken.txt\" \"%~f0\" >nul & echo ERROR: network down & exit /b 1\r\n";
        std::fs::write(&fake, script).unwrap();
        let tools = Tools {
            ytdlp: fake.clone(),
            ytdlp_ours: true,
            gallery_dl: None,
            ffmpeg_dir: None,
            deno: false,
            path_env: std::env::var_os("PATH").unwrap_or_default(),
            found: Default::default(),
        };
        assert_eq!(tools.ytdlp_version().await.as_deref(), Some("2026.01.01"));
        let err = tools.update_ytdlp().await.unwrap_err();
        assert!(format!("{err:#}").contains("network down") || format!("{err:#}").contains("version check"), "{err:#}");
        assert_eq!(std::fs::read_to_string(&fake).unwrap(), script, "the previous yt-dlp was not restored");
        assert_eq!(tools.ytdlp_version().await.as_deref(), Some("2026.01.01"));
        // No backup copies left behind.
        let left: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left.len(), 2, "{left:?}");
    }

    #[tokio::test]
    async fn a_video_is_looked_up_once_for_the_window_and_the_download() {
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("yt-dlp.cmd");
        // Notes how it was called, takes a second, and answers.
        let script = "@echo off\r\necho %* | findstr load-info >nul && (echo pick>>\"%~dp0calls.txt\") || (echo ask>>\"%~dp0calls.txt\")\r\nping -n 2 127.0.0.1 >nul\r\necho {\"id\":\"x\"}\r\n";
        std::fs::write(&fake, script).unwrap();
        let mut tools = Tools::find_in(&[dir.path().to_path_buf()], Default::default());
        if tools.is_none() {
            std::fs::write(dir.path().join(exe("yt-dlp")), "").unwrap();
            tools = Tools::find_in(&[dir.path().to_path_buf()], Default::default());
        }
        let mut tools = tools.unwrap();
        tools.ytdlp = fake;
        tools.path_env = std::env::var_os("PATH").unwrap_or_default();
        let calls = || std::fs::read_to_string(dir.path().join("calls.txt")).unwrap().split_whitespace().map(str::to_owned).collect::<Vec<_>>();
        let (best, sound) = (MediaOpts::default(), MediaOpts { audio: Some("m4a".into()), ..Default::default() });
        let (short, long) = ("https://youtu.be/abc_DEF-123", "https://www.youtube.com/watch?v=abc_DEF-123");

        // Pressed while it is still being looked up: waits for that answer.
        let (_, v) = tokio::join!(tools.look_ahead(&best, short), async {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            tools.video(&best, long).await
        });
        assert_eq!(v.unwrap()["id"], "x");
        assert_eq!(calls(), ["ask"]);
        // Trying again asks for new links.
        tools.video(&best, long).await.unwrap();
        assert_eq!(calls(), ["ask", "ask"]);
        // Another choice than expected is picked from the same answer.
        tools.look_ahead(&best, long).await;
        tools.video(&sound, long).await.unwrap();
        assert_eq!(calls(), ["ask", "ask", "ask", "pick"]);
        let v = serde_json::json!({"requested_formats": [{"height": 720}]});
        let at = |q| MediaOpts { quality: Some(q), ..Default::default() };
        let found = super::Found { key: String::new(), asked: Some(at(1080)), at: std::time::Instant::now(), answer: Default::default() };
        assert!(found.fits(&at(720), &v) && !found.fits(&at(480), &v) && !found.fits(&at(2160), &v) && !found.fits(&sound, &v));
        // Another login may see something else.
        let cookies = dir.path().join("cookies.txt");
        std::fs::write(&cookies, "a").unwrap();
        tools.look_ahead(&best, long).await;
        tools.video(&MediaOpts { cookies: Some(cookies), ..Default::default() }, long).await.unwrap();
        assert_eq!(calls().len(), 6);
    }

    /// yt-dlp and others read settings from the folder they run in.
    #[tokio::test]
    async fn tools_do_not_run_where_anydl_was_started() {
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("yt-dlp.cmd");
        std::fs::write(&fake, "@echo off\r\necho %CD%\r\n").unwrap();
        let ours = [dir.path().to_path_buf()];
        std::fs::write(dir.path().join(exe("yt-dlp")), "").unwrap();
        let tools = Tools::find_in(&ours, Default::default()).unwrap();
        let out = tools.command(&fake).output().await.unwrap();
        let ran_in = std::fs::canonicalize(String::from_utf8_lossy(&out.stdout).trim()).unwrap();
        assert_eq!(ran_in, std::fs::canonicalize(dir.path()).unwrap());
        assert_ne!(ran_in, std::fs::canonicalize(std::env::current_dir().unwrap()).unwrap());
    }

    #[test]
    fn tools_come_only_from_beside_the_installed_program() {
        use super::tool_folders;
        use std::path::Path;
        assert_eq!(tool_folders(Path::new(r"C:\Users\me\AppData\Local\anydl\anydl.exe")), [Path::new(r"C:\Users\me\AppData\Local\anydl\tools")]);
        assert!(tool_folders(Path::new(r"D:\anydl\engine\target\release\anydl.exe")).contains(&r"D:\anydl\tools".into()));
    }

    #[test]
    fn each_tool_is_found_on_its_own_and_user_copies_are_not_updated() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, user) = (d.path().join("a"), d.path().join("b"), d.path().join("user"));
        for p in [&a, &b.join("ffmpeg"), &user] {
            std::fs::create_dir_all(p).unwrap();
        }
        let ours = [a.clone(), b.clone()];
        let path = user.clone().into_os_string();
        assert!(Tools::find_in(&ours, path.clone()).is_none());
        assert_eq!(Tools::missing(None, &crate::toolkit::VIDEO), crate::toolkit::VIDEO);

        std::fs::write(user.join(exe("yt-dlp")), "").unwrap();
        std::fs::write(b.join("ffmpeg").join(exe("ffmpeg")), "").unwrap();
        let t = Tools::find_in(&ours, path.clone()).unwrap();
        assert_eq!(Tools::missing(Some(&t), &crate::toolkit::VIDEO), ["deno"]);
        assert!(!t.can_update_ytdlp());

        std::fs::write(a.join(exe("yt-dlp")), "").unwrap();
        std::fs::write(b.join(exe("deno")), "").unwrap();
        let t = Tools::find_in(&ours, path).unwrap();
        assert!(Tools::missing(Some(&t), &crate::toolkit::VIDEO).is_empty());
        assert!(t.can_update_ytdlp() && !t.has("gallery-dl"));
    }
}
