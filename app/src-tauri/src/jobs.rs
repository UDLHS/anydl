//! The download list: jobs, the queue, pause/resume, saving to disk.

use anydl::{engine, media, probe};
use anyhow::Result;
use indicatif::ProgressBar;
use reqwest::header::{HeaderMap, HeaderValue, COOKIE, REFERER};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{atomic::Ordering::SeqCst, Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter};

pub const CHROME_UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A plain file: our segmented engine.
    File,
    /// Video/audio from a site: yt-dlp + engine + ffmpeg.
    Media,
    /// Images/galleries: gallery-dl.
    Images,
    /// Magnet link or .torrent: librqbit.
    Torrent,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Starts by itself when a slot is free.
    Queued,
    /// "Download later": waits until the queue is started.
    Later,
    Running,
    Paused,
    Done,
    Error,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Job {
    pub id: u64,
    pub url: String,
    pub kind: Kind,
    pub name: String,
    pub dir: PathBuf,
    /// The finished file (or folder, for galleries).
    pub path: Option<PathBuf>,
    pub category: String,
    pub size: u64,
    pub done: u64,
    pub status: Status,
    pub error: Option<String>,
    pub quality: Option<u32>,
    pub audio: Option<String>,
    pub site: String,
    pub description: String,
    pub referer: Option<String>,
    /// Netscape cookies.txt from the browser extension (logged-in sites).
    pub cookies: Option<PathBuf>,
    pub added: u64,
    pub finished: Option<u64>,
    pub resumable: bool,
    /// Torrents: the picked files (None = all).
    #[serde(default)]
    pub files: Option<Vec<usize>>,
    /// Torrents: the saved .torrent, so a restart needs no peers for the file list.
    #[serde(default)]
    pub source: Option<PathBuf>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub download_dir: PathBuf,
    /// Save into Downloads\Video, Downloads\Music...
    pub category_folders: bool,
    pub max_parallel: usize,
    pub max_conns: usize,
    /// KB/s, 0 = no limit.
    pub speed_limit_kb: u64,
    pub clipboard_watch: bool,
    pub close_to_tray: bool,
    pub dark: bool,
    pub default_quality: u32,
    /// Start in the tray when Windows starts (installed copy only).
    pub start_with_windows: bool,
}

impl Default for Settings {
    fn default() -> Self {
        let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        Settings {
            download_dir: home.join("Downloads"),
            category_folders: true,
            max_parallel: 3,
            max_conns: 32,
            speed_limit_kb: 0,
            clipboard_watch: true,
            close_to_tray: true,
            dark: false,
            default_quality: 1080,
            start_with_windows: true,
        }
    }
}

/// What the window draws for one row (job + live numbers).
#[derive(Serialize)]
pub struct JobView {
    #[serde(flatten)]
    pub job: Job,
    pub speed: u64,
    pub conns: usize,
    pub stage: String,
    pub segs: Vec<[u64; 3]>,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    jobs: Vec<Job>,
    next_id: u64,
}

pub struct Manager {
    jobs: Mutex<Vec<Job>>,
    next_id: Mutex<u64>,
    pub settings: Mutex<Settings>,
    live: Mutex<HashMap<u64, Arc<engine::Live>>>,
    global: Mutex<engine::Global>,
    pub tools: Option<media::Tools>,
    pub data_dir: PathBuf,
    app: AppHandle,
    dirty: Mutex<bool>,
    persistence: Mutex<()>,
    torrents: tokio::sync::OnceCell<anydl::torrent::Torrents>,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn global_for(s: &Settings) -> engine::Global {
    engine::Global::new(64, (s.speed_limit_kb > 0).then_some(s.speed_limit_kb.saturating_mul(1024)))
}

impl Manager {
    /// A video or image download (yt-dlp, gallery-dl) is running.
    pub fn media_running(&self) -> bool {
        self.jobs.lock().unwrap().iter().any(|j| j.status == Status::Running && matches!(j.kind, Kind::Media | Kind::Images))
    }

    pub fn new(app: AppHandle, data_dir: PathBuf) -> Result<Arc<Manager>> {
        std::fs::create_dir_all(&data_dir)?;
        // A damaged file must not keep the app from opening: set it aside
        // (never delete it), start fresh, and tell the user once the window is up.
        let mut warnings = vec![];
        let load = |path: PathBuf| -> Result<Option<Vec<u8>>> {
            if !path.try_exists()? {
                return Ok(None);
            }
            Ok(Some(std::fs::read(&path)?))
        };
        fn parse<T: serde::de::DeserializeOwned + Default>(path: &Path, bytes: Option<Vec<u8>>, warnings: &mut Vec<String>) -> T {
            let Some(bytes) = bytes else { return T::default() };
            match serde_json::from_slice(&bytes) {
                Ok(v) => v,
                Err(e) => {
                    let aside = path.with_extension(format!("broken-{}.json", now()));
                    let kept = std::fs::rename(path, &aside).is_ok();
                    warnings.push(format!(
                        "{} was damaged ({e}), so anydl started with a fresh one. {}",
                        path.file_name().unwrap_or_default().to_string_lossy(),
                        if kept { format!("The old file was kept as {}.", aside.display()) } else { "The old file was left in place.".into() }
                    ));
                    T::default()
                }
            }
        }
        let (sp, dp) = (data_dir.join("settings.json"), data_dir.join("downloads.json"));
        let settings: Settings = parse(&sp, load(sp.clone())?, &mut warnings);
        let mut saved: Saved = parse(&dp, load(dp.clone())?, &mut warnings);
        if !warnings.is_empty() {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(3)).await; // let the window load
                let _ = app.emit("startup-warning", warnings.join("\n\n"));
            });
        }
        // Anything running when the app closed is now paused.
        for j in &mut saved.jobs {
            if j.status == Status::Done {
                j.cookies = None;
            }
            if j.status == Status::Running {
                j.status = Status::Paused;
            }
        }
        let next = saved.next_id.max(saved.jobs.iter().map(|j| j.id + 1).max().unwrap_or(1));
        Ok(Arc::new(Manager {
            jobs: Mutex::new(saved.jobs),
            next_id: Mutex::new(next),
            global: Mutex::new(global_for(&settings)),
            settings: Mutex::new(settings),
            live: Default::default(),
            tools: media::Tools::find(),
            data_dir,
            app,
            dirty: Mutex::new(true),
            persistence: Mutex::new(()),
            torrents: tokio::sync::OnceCell::new(),
        }))
    }

    /// The torrent engine, started on first use (it opens a listening port).
    pub async fn torrents(&self) -> Result<&anydl::torrent::Torrents> {
        let t = self
            .torrents
            .get_or_try_init(|| async {
                let dir = self.settings().download_dir;
                anydl::torrent::Torrents::new(&self.data_dir.join("torrent"), &dir).await
            })
            .await?;
        t.set_limit(self.torrent_limit());
        Ok(t)
    }

    fn torrent_limit(&self) -> Option<u64> {
        let kb = self.settings.lock().unwrap().speed_limit_kb;
        (kb > 0).then_some(kb.saturating_mul(1024))
    }

    pub fn settings(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }

    pub fn set_settings(&self, s: Settings) -> Result<()> {
        let _guard = self.persistence.lock().unwrap();
        anyhow::ensure!(
            (1..=256).contains(&s.max_conns) && (1..=256).contains(&s.max_parallel),
            "Invalid connection or queue limit"
        );
        crate::bridge::atomic(&self.data_dir.join("settings.json"), &serde_json::to_vec_pretty(&s)?)?;
        let limit_changed = self.settings.lock().unwrap().speed_limit_kb != s.speed_limit_kb;
        if limit_changed {
            *self.global.lock().unwrap() = global_for(&s); // applies to downloads started from now on
        }
        let on = s.start_with_windows;
        std::thread::spawn(move || crate::assoc::set_autostart(on));
        *self.settings.lock().unwrap() = s;
        if let Some(t) = self.torrents.get() {
            t.set_limit(self.torrent_limit());
        }
        Ok(())
    }

    fn mark(&self) {
        *self.dirty.lock().unwrap() = true;
    }

    pub fn save(&self) -> Result<()> {
        let _guard = self.persistence.lock().unwrap();
        let saved = {
            let next = self.next_id.lock().unwrap();
            Saved { jobs: self.jobs.lock().unwrap().clone(), next_id: *next }
        };
        crate::bridge::atomic(&self.data_dir.join("downloads.json"), &serde_json::to_vec_pretty(&saved)?)?;
        // Playlist entries can share a cookie file. Only collect unreferenced
        // sessions after the new queue has reached disk.
        let external = crate::bridge::externals().lock().unwrap();
        if let Ok(rd) = std::fs::read_dir(self.data_dir.join("cookies")) {
            for e in rd.flatten() {
                let path = e.path();
                let Some(stem) = path.file_stem().and_then(|n| n.to_str()).filter(|n| n.parse::<u64>().is_ok()) else { continue };
                if !path.extension().is_some_and(|v| v == "bin" || v == "txt")
                    || self.data_dir.join("inbox").join(format!("{stem}.msg")).exists()
                    || external.values().any(|e| e.cookies.as_ref() == Some(&path))
                    || saved.jobs.iter().any(|j| j.cookies.as_ref() == Some(&path))
                {
                    continue;
                }
                let _ = std::fs::remove_file(path);
            }
        }
        Ok(())
    }

    pub fn list(&self) -> Vec<JobView> {
        let live = self.live.lock().unwrap();
        self.jobs
            .lock()
            .unwrap()
            .iter()
            .map(|j| {
                let l = live.get(&j.id);
                JobView {
                    job: j.clone(),
                    speed: l.map(|l| l.speed.load(SeqCst)).unwrap_or(0),
                    conns: l.map(|l| l.conns.load(SeqCst)).unwrap_or(0),
                    stage: l.map(|l| l.stage.lock().unwrap().clone()).unwrap_or_default(),
                    segs: l.map(|l| l.segs.lock().unwrap().clone()).unwrap_or_default(),
                }
            })
            .collect()
    }

    /// The folder for a category, following the settings.
    pub fn dir_for(&self, category: &str) -> PathBuf {
        let s = self.settings.lock().unwrap();
        if s.category_folders && !category.is_empty() && category != "General" {
            s.download_dir.join(category)
        } else {
            s.download_dir.clone()
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add(&self, mut job: Job, start: bool) -> u64 {
        let mut next = self.next_id.lock().unwrap();
        job.id = *next;
        *next += 1;
        job.added = now();
        job.status = if start { Status::Queued } else { Status::Later };
        let id = job.id;
        self.jobs.lock().unwrap().insert(0, job);
        drop(next);
        self.mark();
        id
    }

    fn update(&self, id: u64, f: impl FnOnce(&mut Job)) {
        if let Some(j) = self.jobs.lock().unwrap().iter_mut().find(|j| j.id == id) {
            f(j);
        }
        self.mark();
    }

    pub fn fail(&self, id: u64, msg: &str) {
        self.update(id, |j| {
            j.status = Status::Error;
            j.error = Some(msg.into());
        });
    }

    pub fn pause(&self, ids: &[u64]) {
        for id in ids {
            if let Some(l) = self.live.lock().unwrap().get(id) {
                l.cancel.store(true, SeqCst);
            }
            self.update(*id, |j| {
                if matches!(j.status, Status::Queued | Status::Later) {
                    j.status = Status::Paused;
                }
            });
        }
    }

    pub fn resume(&self, ids: &[u64]) {
        for id in ids {
            self.update(*id, |j| {
                if matches!(j.status, Status::Paused | Status::Error | Status::Later) {
                    j.status = Status::Queued;
                    j.error = None;
                }
            });
        }
    }

    pub fn stop_all(&self) {
        let ids: Vec<u64> = self
            .jobs
            .lock()
            .unwrap()
            .iter()
            .filter(|j| matches!(j.status, Status::Running | Status::Queued))
            .map(|j| j.id)
            .collect();
        self.pause(&ids);
    }

    pub fn start_queue(&self) {
        for j in self.jobs.lock().unwrap().iter_mut() {
            if j.status == Status::Later {
                j.status = Status::Queued;
            }
        }
        self.mark();
    }

    pub fn stop_queue(&self) {
        let running: Vec<u64> = {
            let mut jobs = self.jobs.lock().unwrap();
            for j in jobs.iter_mut().filter(|j| j.status == Status::Queued) {
                j.status = Status::Later;
            }
            jobs.iter().filter(|j| j.status == Status::Running).map(|j| j.id).collect()
        };
        for id in &running {
            if let Some(l) = self.live.lock().unwrap().get(id) {
                l.cancel.store(true, SeqCst);
            }
        }
        // Paused by the queue: back to "later" once they stop.
        for id in running {
            self.update(id, |j| j.status = Status::Later);
        }
        self.mark();
    }

    /// Remove from the list; optionally delete the file and leftovers too.
    pub fn remove(&self, ids: &[u64], delete_files: bool) {
        self.pause(ids);
        let removed: Vec<Job> = {
            let mut jobs = self.jobs.lock().unwrap();
            let (gone, keep): (Vec<Job>, Vec<Job>) = jobs.drain(..).partition(|j| ids.contains(&j.id));
            *jobs = keep;
            gone
        };
        for j in removed {
            if j.kind == Kind::File && j.status != Status::Done {
                remove_partials(j.clone());
            }
            if delete_files {
                if let Some(p) = &j.path {
                    if p.is_file() {
                        let _ = std::fs::remove_file(p);
                    } else if j.kind == Kind::Torrent && p.is_dir() && *p == j.dir.join(&j.name) {
                        // The torrent's own folder, which anydl made.
                        let _ = std::fs::remove_dir_all(p);
                    }
                }
            }
            if let Some(s) = &j.source {
                if s.starts_with(self.data_dir.join("torrents")) {
                    let _ = std::fs::remove_file(s);
                }
            }
        }
        self.mark();
    }

    pub fn remove_done(&self) {
        let ids: Vec<u64> = self.jobs.lock().unwrap().iter().filter(|j| j.status == Status::Done).map(|j| j.id).collect();
        self.remove(&ids, false);
    }

    pub fn get(&self, id: u64) -> Option<Job> {
        self.jobs.lock().unwrap().iter().find(|j| j.id == id).cloned()
    }

    /// Twice a second: start queued downloads while there's room, save.
    pub async fn run(self: Arc<Self>) {
        let mut tick = tokio::time::interval(Duration::from_millis(500));
        let mut n = 0u64;
        loop {
            tick.tick().await;
            n += 1;
            let max = self.settings.lock().unwrap().max_parallel.max(1);
            let to_start: Vec<_> = {
                let mut active = self.live.lock().unwrap();
                let mut jobs = self.jobs.lock().unwrap();
                let running = active.len();
                // Oldest first, like a queue.
                let mut waiting: Vec<&mut Job> =
                    jobs.iter_mut().filter(|j| j.status == Status::Queued && !active.contains_key(&j.id)).collect();
                waiting.sort_by_key(|j| j.added);
                waiting
                    .into_iter()
                    .take(max.saturating_sub(running))
                    .map(|j| {
                        j.status = Status::Running;
                        let live = Arc::new(engine::Live::default());
                        active.insert(j.id, live.clone());
                        (j.clone(), live)
                    })
                    .collect()
            };
            for (job, live) in to_start {
                self.mark();
                let me = self.clone();
                tokio::spawn(async move { me.run_job(job, live).await });
            }
            // Copy live progress into the rows (so it survives a restart).
            {
                let live = self.live.lock().unwrap();
                let mut jobs = self.jobs.lock().unwrap();
                for j in jobs.iter_mut().filter(|j| j.status == Status::Running) {
                    if let Some(l) = live.get(&j.id) {
                        let total = l.total.load(SeqCst);
                        if total > 0 {
                            j.size = total;
                        }
                        j.done = l.done.load(SeqCst);
                    }
                }
            }
            if n % 4 == 0 && std::mem::take(&mut *self.dirty.lock().unwrap()) {
                if let Err(e) = self.save() {
                    self.mark();
                    let _ = self.app.emit("save-error", e.to_string());
                }
            }
        }
    }

    async fn run_job(self: Arc<Self>, job: Job, live: Arc<engine::Live>) {
        let id = job.id;
        live.set_stage("Connecting");
        let result = async {
            if live.cancelled() {
                return Err(engine::Paused.into());
            }
            let session = crate::bridge::cookie_session(&self.data_dir, job.cookies.as_ref())?;
            let mut task = job.clone();
            task.cookies = session.as_ref().map(|p| p.to_path_buf());
            self.download(&task, &live).await
        }
        .await;
        // The site changed under yt-dlp: get a newer one and try once more.
        if let Err(e) = &result {
            if media::looks_outdated(e) {
                let me = self.clone();
                tokio::spawn(async move {
                    if crate::updater::update_after_error(&me, &me.app).await {
                        me.resume(&[id]);
                    }
                });
            }
        }
        let mut notify = None;
        self.update(id, |j| match result {
            Ok(path) => {
                let size = std::fs::metadata(&path).ok().filter(|m| m.is_file()).map(|m| m.len());
                if let Some(s) = size {
                    j.size = s;
                }
                j.done = j.size;
                if path.is_file() {
                    j.name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(j.name.clone());
                }
                j.path = Some(path);
                j.cookies = None;
                j.status = Status::Done;
                j.finished = Some(now());
                j.error = None;
                notify = Some(("done", j.name.clone()));
            }
            Err(e) if engine::is_paused(&e) => {
                // The queue's "stop" set it to Later already; keep that.
                if j.status == Status::Running {
                    j.status = Status::Paused;
                }
            }
            Err(e) => {
                j.status = Status::Error;
                j.error = Some(format!("{e:#}").lines().next().unwrap_or("failed").to_string());
                notify = Some(("error", j.name.clone()));
            }
        });
        self.live.lock().unwrap().remove(&id);
        if let Some((what, name)) = notify {
            let _ = self.app.emit("job-finished", serde_json::json!({ "id": id, "what": what, "name": name }));
        }
    }

    fn headers(job: &Job) -> HeaderMap {
        let mut h = HeaderMap::new();
        if let Some(r) = job.referer.as_deref().and_then(|r| HeaderValue::from_str(r).ok()) {
            h.insert(REFERER, r);
        }
        if let Some(c) = job.cookies.as_deref().and_then(|p| cookie_header_for(p, &job.url)) {
            if let Ok(v) = HeaderValue::from_str(&c) {
                h.insert(COOKIE, v);
            }
        }
        h
    }

    async fn download(&self, job: &Job, live: &Arc<engine::Live>) -> Result<PathBuf> {
        let s = self.settings();
        let global = self.global.lock().unwrap().clone();
        let opts = engine::Options {
            max_conns: s.max_conns.max(1),
            user_agent: CHROME_UA.into(),
            live: Some(live.clone()),
            ..Default::default()
        };
        let pb = ProgressBar::hidden();
        match job.kind {
            Kind::File => {
                live.set_stage("Receiving data");
                let headers = Self::headers(job);
                // Browser identity first, then our own: use whichever gets the file.
                let mut got = None;
                let mut last_err = None;
                for ua in [CHROME_UA, concat!("anydl/", env!("CARGO_PKG_VERSION"))] {
                    let client = engine::make_client(ua, None)?;
                    match probe::probe_with(&client, &job.url, &headers).await {
                        Ok(info) if info.content_type.as_deref().is_some_and(|t| t.starts_with("text/html")) => {
                            last_err = Some(anyhow::anyhow!(
                                "the server sent a web page instead of the file (link expired or login needed)"
                            ));
                        }
                        Ok(info) => {
                            got = Some((ua, client, info));
                            break;
                        }
                        Err(e) => last_err = Some(e),
                    }
                }
                let Some((ua, client, info)) = got else {
                    return Err(last_err.unwrap_or_else(|| anyhow::anyhow!("couldn't reach the server")));
                };
                self.update(job.id, |j| j.resumable = info.ranges && info.validator().is_some());
                let opts = engine::Options { headers, user_agent: ua.to_string(), ..opts };
                let out = engine::download(&client, &info, &job.dir, Some(&job.name), &opts, &global, &pb).await?;
                Ok(out.path)
            }
            Kind::Torrent => {
                let t = self.torrents().await?;
                let src = match &job.source {
                    Some(p) if p.is_file() => p.display().to_string(),
                    _ => job.url.clone(),
                };
                t.download(&src, &job.dir, job.files.clone(), live.clone()).await
            }
            Kind::Media | Kind::Images => {
                let tools = self.tools.as_ref().ok_or_else(|| anyhow::anyhow!("yt-dlp not found in the tools folder"))?;
                let mo = media::MediaOpts {
                    quality: job.quality,
                    audio: job.audio.clone(),
                    cookies: job.cookies.clone(),
                    no_playlist: true,
                    ..Default::default()
                };
                let mp = indicatif::MultiProgress::with_draw_target(indicatif::ProgressDrawTarget::hidden());
                let ctx = media::Ctx { tools, mo: &mo, opts: &opts, global: &global, dir: &job.dir, mp: &mp, jobs: 1 };
                if job.kind == Kind::Images {
                    media::download_gallery(&ctx, &job.url, &pb).await
                } else {
                    media::download_one(&ctx, &job.url, &pb).await
                }
            }
        }
    }
}

/// The partial files (`.anydl-part` + `.anydl`) a removed download left.
/// A matching name alone doesn't prove ownership (another job or download
/// may use it), so only sidecars recording this job's own link qualify.
fn owned_partials(j: &Job) -> Vec<(PathBuf, PathBuf)> {
    let Ok(link) = url::Url::parse(&j.url).map(|u| u.to_string()) else { return vec![] };
    let name = anydl::probe::sanitize_filename(&j.name);
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name.as_str(), ""),
    };
    // The engine adds " (1)", " (2)"... when the plain name is taken.
    (0..=20)
        .map(|i| if i == 0 { name.clone() } else { format!("{stem} ({i}){ext}") })
        .filter_map(|n| {
            let side = j.dir.join(format!("{n}.anydl"));
            let meta = anydl::meta::Meta::load(&side)?;
            (meta.origin.as_deref().unwrap_or(&meta.url) == link).then(|| (j.dir.join(format!("{n}.anydl-part")), side))
        })
        .collect()
}

/// Delete them in the background: the paused engine may still hold the
/// partial file open (and locked) for a moment.
fn remove_partials(j: Job) {
    std::thread::spawn(move || {
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(500));
            let left: Vec<_> = owned_partials(&j)
                .into_iter()
                .filter(|(part, side)| {
                    let part_gone = std::fs::remove_file(part).is_ok() || !part.exists();
                    // Keep the sidecar until the data is gone, so a retry can still prove ownership.
                    !(part_gone && (std::fs::remove_file(side).is_ok() || !side.exists()))
                })
                .collect();
            if left.is_empty() {
                return;
            }
        }
    });
}

/// Build a Cookie header for `url` from a Netscape cookies.txt.
pub fn cookie_header_for(path: &Path, url: &str) -> Option<String> {
    let url = url::Url::parse(url).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    let text = std::fs::read_to_string(path).ok()?;
    let pairs: Vec<String> = text
        .lines()
        .filter(|l| !l.starts_with('#') || l.starts_with("#HttpOnly_"))
        .filter_map(|l| {
            let f: Vec<&str> = l.trim_start_matches("#HttpOnly_").split('\t').collect();
            if f.len() < 7 {
                return None;
            }
            let domain = f[0].trim_start_matches('.').to_ascii_lowercase();
            if domain.is_empty() || (host != domain && (f[1] != "TRUE" || !host.ends_with(&format!(".{domain}")))) {
                return None;
            }
            if f[3] == "TRUE" && url.scheme() != "https" {
                return None;
            }
            let exp = f[4].parse::<u64>().ok()?;
            if exp != 0 && exp <= now() {
                return None;
            }
            let suffix = url.path().strip_prefix(f[2])?;
            if !suffix.is_empty() && !f[2].ends_with('/') && !suffix.starts_with('/') {
                return None;
            }
            Some(format!("{}={}", f[5], f[6]))
        })
        .collect();
    (!pairs.is_empty()).then(|| pairs.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn removes_only_its_own_partials() {
        let dir = tempfile::tempdir().unwrap();
        let job = |url: &str| Job {
            id: 1,
            url: url.into(),
            kind: Kind::File,
            name: "setup.exe".into(),
            dir: dir.path().into(),
            path: None,
            category: "Programs".into(),
            size: 0,
            done: 0,
            status: Status::Paused,
            error: None,
            quality: None,
            audio: None,
            site: String::new(),
            description: String::new(),
            referer: None,
            cookies: None,
            added: 0,
            finished: None,
            resumable: true,
            files: None,
            source: None,
        };
        let sidecar = |name: &str, origin: &str| {
            anydl::meta::Meta {
                url: format!("{origin}?sig=x"),
                origin: Some(origin.into()),
                sha256: None,
                total: 4,
                etag: Some("\"v\"".into()),
                last_modified: None,
                segs: vec![],
            }
            .save(&dir.path().join(format!("{name}.anydl")))
            .unwrap();
            std::fs::write(dir.path().join(format!("{name}.anydl-part")), b"data").unwrap();
        };
        // Same name, other link: another download's data. "(1)": this job's.
        sidecar("setup.exe", "https://other.example/setup.exe");
        sidecar("setup (1).exe", "https://example.org/setup.exe");
        let mine = owned_partials(&job("https://example.org/setup.exe"));
        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0].0, dir.path().join("setup (1).exe.anydl-part"));
        assert!(owned_partials(&job("https://nobody.example/setup.exe")).is_empty());
    }

    #[test]
    fn respects_cookie_scope() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.txt");
        std::fs::write(
            &path,
            concat!(
                "#HttpOnly_example.org\tFALSE\t/account\tTRUE\t0\tsession\tx\n",
                ".example.org\tTRUE\t/\tFALSE\t0\tlanguage\ten\n",
                ".example.org\tTRUE\t/\tFALSE\t1\tstale\ty\n"
            ),
        )
        .unwrap();
        let header = |url| cookie_header_for(&path, url);
        assert_eq!(header("https://example.org/account/file").unwrap(), "session=x; language=en");
        for url in ["http://example.org/account", "https://sub.example.org/account", "https://example.org/accounts"] {
            assert_eq!(header(url).unwrap(), "language=en");
        }
        assert!(header("https://otherexample.org/account").is_none());
    }
}
