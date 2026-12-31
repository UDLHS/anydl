//! The download list: jobs, the queue, pause/resume, saving to disk.

use anydl::{engine, media, probe};
use anyhow::Result;
use indicatif::ProgressBar;
use reqwest::header::{HeaderMap, HeaderValue, REFERER};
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
    /// The browser those cookies belong to.
    #[serde(default)]
    pub user_agent: Option<String>,
    pub added: u64,
    pub finished: Option<u64>,
    pub resumable: bool,
    #[serde(default)]
    pub response: String,
    #[serde(default)]
    pub resume_reason: String,
    #[serde(default)]
    pub browser_token: Option<u64>,
    /// Torrents: the picked files (None = all).
    #[serde(default)]
    pub files: Option<Vec<usize>>,
    /// Torrents: the saved .torrent, so a restart needs no peers for the file list.
    #[serde(default)]
    pub source: Option<PathBuf>,
    /// Random id this job writes into its partial file's sidecar: the proof,
    /// when deleting, that a partial file is this job's and not another's.
    #[serde(default)]
    pub owner: Option<String>,
    /// The name the engine reserved for this job (its partial files are
    /// `<part>.anydl-part` and `<part>.anydl`); for torrents, the file or
    /// folder this job created.
    #[serde(default)]
    pub part: Option<PathBuf>,
    /// A web page the user chose to save as it is (.html): a page answer is
    /// the file here, not a failure.
    #[serde(default)]
    pub page: bool,
}

/// A new random job owner id (128 bits).
pub fn new_owner() -> String {
    use ring::rand::SecureRandom;
    let mut b = [0u8; 16];
    ring::rand::SystemRandom::new().fill(&mut b).expect("system random");
    b.iter().map(|x| format!("{x:02x}")).collect()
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
    /// Install new versions of anydl by itself.
    pub auto_update: bool,
    /// Show a small window when a download finishes.
    pub show_finished: bool,
    /// Torrents: ask the router to open our port (UPnP).
    pub upnp: bool,
    /// The user has answered the first-run questions. On a new installation,
    /// everything they ask about stays off until then.
    pub setup_done: bool,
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
            clipboard_watch: false,
            close_to_tray: true,
            dark: false,
            default_quality: 1080,
            start_with_windows: false,
            auto_update: true,
            show_finished: true,
            upnp: false,
            setup_done: false,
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
    tools: Mutex<Option<Arc<media::Tools>>>,
    pub data_dir: PathBuf,
    app: AppHandle,
    dirty: Mutex<bool>,
    wake: tokio::sync::Notify,
    persistence: Mutex<()>,
    torrents: tokio::sync::OnceCell<anydl::torrent::Torrents>,
    /// Problems found while loading, for the window to show once it is ready.
    pub warnings: Mutex<Vec<String>>,
    /// Files that must not be written this run (see `persist`).
    jobs_read_only: bool,
    settings_read_only: bool,
    /// The list was reset or restored: cookie files it no longer names may
    /// still belong to the damaged one, so keep them.
    keep_cookies: bool,
}

/// Repairs a loaded download list: duplicate ids get new ones (both rows
/// kept) and the next id is above every id in use.
fn check_saved(s: &mut Saved) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut next = s.next_id.max(s.jobs.iter().map(|j| j.id + 1).max().unwrap_or(1));
    let mut fixed = 0;
    for j in &mut s.jobs {
        if !seen.insert(j.id) {
            j.id = next;
            next += 1;
            seen.insert(j.id);
            fixed += 1;
        }
    }
    s.next_id = next;
    if fixed > 0 {
        vec![format!("{fixed} downloads shared an id with another and were given new ones.")]
    } else {
        vec![]
    }
}

fn check_settings(s: &mut Settings) -> Vec<String> {
    let before = (s.max_conns, s.max_parallel);
    s.max_conns = s.max_conns.clamp(1, 256);
    s.max_parallel = s.max_parallel.clamp(1, 256);
    if before != (s.max_conns, s.max_parallel) {
        vec!["Some settings were out of range and were reset to the nearest allowed value.".into()]
    } else {
        vec![]
    }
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

    /// Anything is downloading, or about to.
    pub fn busy(&self) -> bool {
        self.jobs.lock().unwrap().iter().any(|j| matches!(j.status, Status::Running | Status::Queued))
    }

    pub fn new(app: AppHandle, data_dir: PathBuf) -> Result<Arc<Manager>> {
        std::fs::create_dir_all(&data_dir)?;
        // A damaged file must not keep the app from opening, and must never
        // be lost: see `persist`.
        let (sp, dp) = (data_dir.join("settings.json"), data_dir.join("downloads.json"));
        let ops = crate::persist::RealOps;
        let settings = crate::persist::load(&sp, &ops, now(), check_settings);
        let list = crate::persist::load(&dp, &ops, now(), check_saved);
        let warnings: Vec<String> = settings.warnings.into_iter().chain(list.warnings).collect();
        let (settings_read_only, jobs_read_only, keep_cookies) = (settings.read_only, list.read_only, list.recovered);
        let (settings, mut saved): (Settings, Saved) = (settings.value, list.value);
        // Anything running when the app closed is now paused.
        for j in &mut saved.jobs {
            // Jobs from 0.1.1 and earlier: they adopt their partial on next start.
            j.owner.get_or_insert_with(new_owner);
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
            tools: Mutex::new(media::Tools::find().map(Arc::new)),
            data_dir,
            app,
            dirty: Mutex::new(true),
            wake: Default::default(),
            persistence: Mutex::new(()),
            torrents: tokio::sync::OnceCell::new(),
            warnings: Mutex::new(warnings),
            jobs_read_only,
            settings_read_only,
            keep_cookies,
        }))
    }

    /// The media tools found on this PC.
    pub fn tools(&self) -> Option<Arc<media::Tools>> {
        self.tools.lock().unwrap().clone()
    }

    /// Look again, after an install. Running jobs keep the ones they started with.
    pub fn reload_tools(&self) {
        *self.tools.lock().unwrap() = media::Tools::find().map(Arc::new);
    }

    /// Connection and speed limits shared by all downloads.
    pub fn global(&self) -> engine::Global {
        self.global.lock().unwrap().clone()
    }

    /// The torrent engine, started on first use (it opens a listening port).
    pub async fn torrents(&self) -> Result<&anydl::torrent::Torrents> {
        let t = self
            .torrents
            .get_or_try_init(|| async {
                let s = self.settings();
                anydl::torrent::Torrents::new(&self.data_dir.join("torrent"), &s.download_dir, s.upnp).await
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
        anyhow::ensure!(
            !self.settings_read_only,
            "Settings are read-only this time (see the message shown at start), so they were not saved."
        );
        crate::bridge::atomic(&self.data_dir.join("settings.json"), &crate::persist::to_json(&s)?)?;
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
        if self.jobs_read_only {
            return Ok(());
        }
        crate::bridge::atomic(&self.data_dir.join("downloads.json"), &crate::persist::to_json(&saved)?)?;
        if self.keep_cookies {
            return Ok(());
        }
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
                    || self.jobs.lock().unwrap().iter().any(|j| j.cookies.as_ref() == Some(&path))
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
                let segs = l.map(|l| l.segs.lock().unwrap().clone()).unwrap_or_default();
                let mut job = j.clone();
                if let Some(l) = l.filter(|l| j.status == Status::Running || l.hold.load(SeqCst)) {
                    // The read in flight when Pause was clicked can still
                    // deliver a chunk. Render both counts from one snapshot.
                    job.done = match segs.as_slice() {
                        [[0, _, pos]] if j.kind == Kind::File && !j.resumable => *pos,
                        _ => l.done.load(SeqCst),
                    };
                    let total = l.total.load(SeqCst);
                    if total > 0 { job.size = total; }
                }
                JobView {
                    job,
                    speed: l.map(|l| l.speed.load(SeqCst)).unwrap_or(0),
                    conns: l.map(|l| l.conns.load(SeqCst)).unwrap_or(0),
                    stage: l.map(|l| l.stage.lock().unwrap().clone()).unwrap_or_default(),
                    segs,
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
        job.owner.get_or_insert_with(new_owner);
        job.status = if start { Status::Queued } else { Status::Later };
        let id = job.id;
        self.jobs.lock().unwrap().insert(0, job);
        drop(next);
        self.mark();
        if start { self.wake.notify_one(); }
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
            let active = self.live.lock().unwrap();
            self.update(*id, |j| {
                if let Some(l) = active.get(id) {
                    if j.status == Status::Running && j.kind == Kind::File && !j.resumable && !j.response.is_empty() && !l.cancelled() {
                        l.hold.store(true, SeqCst);
                        j.done = l.done.load(SeqCst);
                        j.status = Status::Paused;
                    } else if j.status == Status::Running {
                        l.cancel.store(true, SeqCst);
                    }
                } else if matches!(j.status, Status::Queued | Status::Later) {
                    j.status = Status::Paused;
                }
            });
        }
    }

    pub fn resume(&self, ids: &[u64]) {
        for id in ids {
            let active = self.live.lock().unwrap();
            self.update(*id, |j| {
                if j.status == Status::Paused && active.get(id).is_some_and(|l| l.hold.swap(false, SeqCst)) {
                    j.status = Status::Running;
                } else if matches!(j.status, Status::Paused | Status::Error | Status::Later) {
                    j.status = Status::Queued;
                    j.error = None;
                }
            });
        }
        self.wake.notify_one();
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
        let active = self.live.lock().unwrap();
        for id in ids {
            if let Some(l) = active.get(id) { l.cancel.store(true, SeqCst); }
        }
        let removed: Vec<Job> = {
            let mut jobs = self.jobs.lock().unwrap();
            let (gone, keep): (Vec<Job>, Vec<Job>) = jobs.drain(..).partition(|j| ids.contains(&j.id));
            *jobs = keep;
            gone
        };
        drop(active);
        let others: Vec<String> = self.jobs.lock().unwrap().iter().map(|j| j.url.clone()).collect();
        for mut j in removed {
            if j.kind == Kind::File && j.status != Status::Done {
                if let Some(l) = self.live.lock().unwrap().get(&j.id) {
                    j.part = l.path.lock().unwrap().clone().or(j.part);
                }
                remove_partials(j.clone(), others.contains(&j.url));
            }
            if delete_files {
                if j.kind == Kind::Torrent {
                    remove_torrent_files(&j);
                } else if let Some(p) = &j.path {
                    if p.is_file() {
                        let _ = std::fs::remove_file(p);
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

    pub fn browser_job(&self, token: u64) -> Option<Job> {
        let live = self.live.lock().unwrap();
        let mut job = self.jobs.lock().unwrap().iter().find(|j| j.browser_token == Some(token)).cloned()?;
        if let Some(l) = live.get(&job.id) {
            job.done = l.done.load(SeqCst);
        }
        Some(job)
    }

    /// Twice a second: start queued downloads while there's room, save.
    pub async fn run(self: Arc<Self>) {
        let mut tick = tokio::time::interval(Duration::from_millis(500));
        let mut n = 0u64;
        loop {
            tokio::select! {
                _ = tick.tick() => {},
                _ = self.wake.notified() => {},
            }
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
                        j.response.clear();
                        j.resume_reason.clear();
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
                        if j.part.is_none() {
                            j.part = l.path.lock().unwrap().clone();
                        }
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
            // Direct downloads keep cookies in memory; external tools need a file.
            let (session, creds) = if job.kind == Kind::File {
                let text = crate::bridge::cookie_plain(&self.data_dir, job.cookies.as_ref())?;
                (None, text.map(|t| anydl::auth::Credentials::from_netscape(&t)).unwrap_or_default())
            } else {
                (crate::bridge::cookie_session(&self.data_dir, job.cookies.as_ref())?, Default::default())
            };
            let mut task = job.clone();
            task.cookies = session.as_ref().map(|p| p.to_path_buf());
            self.download(&task, creds, &live).await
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
        self.update(id, |j| {
            if let Some(path) = live.path.lock().unwrap().clone() { j.part = Some(path); }
            j.done = live.done.load(SeqCst);
            match result {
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
            }
        });
        self.live.lock().unwrap().remove(&id);
        if let Some((what, name)) = notify {
            if what == "done" && self.settings().show_finished {
                crate::finished::add(&self.app, id);
            }
            let _ = self.app.emit("job-finished", serde_json::json!({ "id": id, "what": what, "name": name }));
        }
    }

    fn headers(job: &Job) -> HeaderMap {
        let mut h = HeaderMap::new();
        if let Some(r) = job.referer.as_deref().and_then(|r| HeaderValue::from_str(r).ok()) {
            h.insert(REFERER, r);
        }
        h
    }

    async fn download(&self, job: &Job, creds: anydl::auth::Credentials, live: &Arc<engine::Live>) -> Result<PathBuf> {
        let s = self.settings();
        let global = self.global.lock().unwrap().clone();
        let opts = engine::Options {
            max_conns: s.max_conns.max(1),
            user_agent: CHROME_UA.into(),
            owner: job.owner.clone(),
            live: Some(live.clone()),
            ..Default::default()
        };
        let pb = ProgressBar::hidden();
        match job.kind {
            Kind::File => {
                live.set_stage("Connecting");
                let headers = Self::headers(job);
                // Browser identity first, then our own: use whichever gets the file.
                let mut got = None;
                let mut last_err = None;
                let mut page = false;
                for (ua, creds) in identities(job.user_agent.as_deref(), &creds) {
                    let client = engine::make_client(&ua, None)?;
                    let opened = tokio::select! {
                        result = probe::open(&client, &job.url, &headers, &creds, &ua) => result,
                        _ = async { while !live.cancelled() { tokio::time::sleep(Duration::from_millis(75)).await; } } => return Err(engine::Paused.into()),
                    };
                    match opened {
                        Ok((info, _)) if !job.page && probe::is_html_type(info.content_type.as_deref()) => {
                            page = true;
                            last_err.get_or_insert(anyhow::anyhow!(
                                "the server sent a web page instead of the file (link expired or login needed)"
                            ));
                        }
                        Ok((info, opened)) => {
                            got = Some((ua, creds, client, info, opened));
                            break;
                        }
                        Err(e) => {
                            last_err.get_or_insert(e);
                        }
                    }
                    // Chrome holds the original response. Release it on failure
                    // instead of making a second anonymous request to this site.
                    if job.browser_token.is_some() { break; }
                }
                // The link's name said file, so nobody looked closer when it was
                // added. It may be a download page that links to the file.
                if got.is_none() && page && job.browser_token.is_none() {
                    let ua = job.user_agent.clone().unwrap_or_else(|| CHROME_UA.into());
                    let client = engine::make_client(&ua, None)?;
                    let found = tokio::select! {
                        result = anydl::scan::same_file(&client, &job.url, &headers, &creds, &ua) => result,
                        _ = async { while !live.cancelled() { tokio::time::sleep(Duration::from_millis(75)).await; } } => return Err(engine::Paused.into()),
                    };
                    got = found.map(|(info, opened)| (ua, creds.clone(), client, info, opened));
                }
                let Some((ua, creds, client, info, opened)) = got else {
                    return Err(last_err.unwrap_or_else(|| anyhow::anyhow!("couldn't reach the server")));
                };
                live.set_stage("Receiving data");
                if job.browser_token.is_some() && job.size > 0 && info.total.is_some_and(|n| n != job.size) {
                    anyhow::bail!("File size differs from Chrome's response. Returning the original download to Chrome.");
                }
                self.update(job.id, |j| {
                    j.resumable = info.ranges && info.validator().is_some();
                    j.response = info.response.clone();
                    j.resume_reason = info.resume_reason().into();
                    if let Some(n) = info.total { j.size = n; }
                });
                let opts = engine::Options { headers, credentials: creds, user_agent: ua, ..opts };
                let out = engine::download_opened(&client, &info, opened, &job.dir, Some(&job.name), &opts, &global, &pb).await?;
                Ok(out.path)
            }
            Kind::Torrent => {
                let t = self.torrents().await?;
                let src = match &job.source {
                    Some(p) if p.is_file() => p.display().to_string(),
                    _ => job.url.clone(),
                };
                // Never started before: it must not write into existing files.
                let fresh = job.part.is_none() && job.done == 0;
                t.download(&src, &job.dir, job.files.clone(), fresh, live.clone()).await
            }
            Kind::Media | Kind::Images => {
                let tools = self.tools();
                crate::tools::required(tools.as_deref(), job.kind == Kind::Images).map_err(anyhow::Error::msg)?;
                let tools = tools.as_deref().expect("checked above");
                let mo = media::MediaOpts {
                    output_name: Some(job.name.clone()),
                    quality: job.quality,
                    audio: job.audio.clone(),
                    cookies: job.cookies.clone(),
                    no_playlist: true,
                    referer: crate::inspect::player_of(&job.url, job.referer.as_deref()),
                    user_agent: crate::inspect::player_of(&job.url, job.referer.as_deref()).and(job.user_agent.clone()),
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
/// Only files whose sidecar carries this job's owner id are its own. Jobs
/// from before owner ids (no `part` recorded) fall back to the link the
/// sidecar records, and only when no other job in the list has that link.
fn owned_partials(j: &Job, link_shared: bool) -> Vec<(PathBuf, PathBuf)> {
    let pair = |n: &Path| {
        let mut part = n.as_os_str().to_owned();
        part.push(".anydl-part");
        let mut side = n.as_os_str().to_owned();
        side.push(".anydl");
        (PathBuf::from(part), PathBuf::from(side))
    };
    if let (Some(name), Some(owner)) = (&j.part, &j.owner) {
        let (part, side) = pair(name);
        return match anydl::meta::Meta::load(&side) {
            Some(m) if m.owner.as_deref() == Some(owner.as_str()) => vec![(part, side)],
            _ => vec![],
        };
    }
    if link_shared {
        return vec![];
    }
    let Ok(link) = url::Url::parse(&j.url).map(|u| u.to_string()) else { return vec![] };
    let name = anydl::probe::sanitize_filename(&j.name);
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name.as_str(), ""),
    };
    (0..=20)
        .map(|i| j.dir.join(if i == 0 { name.clone() } else { format!("{stem} ({i}){ext}") }))
        .filter(|n| {
            anydl::meta::Meta::load(&pair(n).1)
                .is_some_and(|m| m.owner.is_none() && m.origin.as_deref().unwrap_or(&m.url) == link)
        })
        .take(1) // only one can be proven the job's; leave any others
        .map(|n| pair(&n))
        .collect()
}

/// Delete them in the background: the paused engine may still hold the
/// partial file open (and locked) for a moment.
fn remove_partials(j: Job, link_shared: bool) {
    let found = owned_partials(&j, link_shared);
    std::thread::spawn(move || {
        let mut left = found;
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(500));
            left.retain(|(part, side)| {
                let part_gone = std::fs::remove_file(part).is_ok() || !part.exists();
                // Keep the sidecar until the data is gone, so a retry can still prove ownership.
                !(part_gone && (std::fs::remove_file(side).is_ok() || !side.exists()))
            });
            if left.is_empty() {
                return;
            }
        }
    });
}

/// The files a removed torrent wrote, as its saved .torrent lists them. Never
/// removes a folder that still holds anything else.
fn remove_torrent_files(j: &Job) {
    let Some(bytes) = j.source.as_ref().and_then(|s| std::fs::read(s).ok()) else { return };
    let Ok((name, multi, files)) = anydl::torrent::files_of(&bytes) else { return };
    let base = if multi { j.part.clone().unwrap_or_else(|| j.dir.join(&name)) } else { j.dir.clone() };
    let mut dirs = std::collections::BTreeSet::new();
    for f in &files {
        let p = base.join(f);
        if p.is_file() {
            let _ = std::fs::remove_file(&p);
        }
        let mut d = p.parent();
        while let Some(x) = d.filter(|x| x.starts_with(&base) && *x != j.dir) {
            dirs.insert(x.to_path_buf());
            d = x.parent();
        }
    }
    // Deepest first; remove_dir fails (harmlessly) on a folder that isn't empty.
    for d in dirs.iter().rev() {
        let _ = std::fs::remove_dir(d);
    }
}

/// Who to be when asking for a file, best first: the browser, then ourselves
/// (some servers only give a plain client the file). Logins only go out under
/// the browser's own name: a site may end a session that changes its browser.
pub fn identities(browser: Option<&str>, creds: &anydl::auth::Credentials) -> Vec<(String, anydl::auth::Credentials)> {
    let own = concat!("anydl/", env!("CARGO_PKG_VERSION"));
    vec![(browser.unwrap_or(CHROME_UA).to_string(), creds.clone()), (own.to_string(), Default::default())]
}

/// Browser cookies from a (decrypted, session-only) Netscape cookies.txt,
/// each keeping its domain, path, Secure flag and expiry.
pub fn credentials_from(path: Option<&Path>) -> anydl::auth::Credentials {
    path.and_then(|p| std::fs::read_to_string(p).ok()).map(|t| anydl::auth::Credentials::from_netscape(&t)).unwrap_or_default()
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
            user_agent: None,
            added: 0,
            finished: None,
            resumable: true,
            response: String::new(),
            resume_reason: String::new(),
            browser_token: None,
            files: None,
            source: None,
            owner: None,
            part: None,
            page: false,
        };
        let sidecar = |name: &str, origin: &str| {
            anydl::meta::Meta {
                url: format!("{origin}?sig=x"),
                origin: Some(origin.into()),
                owner: None,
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
        let mine = owned_partials(&job("https://example.org/setup.exe"), false);
        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0].0, dir.path().join("setup (1).exe.anydl-part"));
        assert!(owned_partials(&job("https://nobody.example/setup.exe"), false).is_empty());
        // Another job in the list has the same link: neither can prove it.
        assert!(owned_partials(&job("https://example.org/setup.exe"), true).is_empty());

        // With an owner id: only the exact reserved name, only with our id,
        // whatever its suffix (here " (37)", beyond any guessed range).
        let owned = |name: &str, owner: Option<&str>| {
            let m = anydl::meta::Meta {
                url: "https://example.org/setup.exe".into(),
                origin: None,
                owner: owner.map(String::from),
                sha256: None,
                total: 4,
                etag: Some("\"v\"".into()),
                last_modified: None,
                segs: vec![],
            };
            m.save(&dir.path().join(format!("{name}.anydl"))).unwrap();
            std::fs::write(dir.path().join(format!("{name}.anydl-part")), b"data").unwrap();
        };
        owned("setup (37).exe", Some("job-a"));
        owned("setup (38).exe", Some("job-b"));
        let mut a = job("https://example.org/setup.exe");
        a.owner = Some("job-a".into());
        a.part = Some(dir.path().join("setup (37).exe"));
        assert_eq!(owned_partials(&a, true), [(dir.path().join("setup (37).exe.anydl-part"), dir.path().join("setup (37).exe.anydl"))]);
        a.part = Some(dir.path().join("setup (38).exe")); // someone else's file now
        assert!(owned_partials(&a, false).is_empty());
    }

    #[test]
    fn removing_a_torrent_keeps_unrelated_files() {
        let dir = tempfile::tempdir().unwrap();
        // A two-file torrent "pack": a.txt and sub/b.txt.
        let s = |x: &str| format!("{}:{x}", x.len());
        let files = format!("d6:lengthi1e4:pathl{}eed6:lengthi1e4:pathl{}{}ee", s("a.txt"), s("sub"), s("b.txt"));
        let t = format!("d4:infod5:filesl{files}e4:name{}12:piece lengthi16384e6:pieces20:{}ee", s("pack"), "x".repeat(20));
        let src = dir.path().join("pack.torrent");
        std::fs::write(&src, t).unwrap();
        let pack = dir.path().join("pack");
        std::fs::create_dir_all(pack.join("sub")).unwrap();
        for f in ["a.txt", "sub/b.txt", "notes.txt", "sub/mine.doc"] {
            std::fs::write(pack.join(f), b"x").unwrap();
        }
        let mut j = Job {
            id: 1,
            url: "magnet:?xt=urn:btih:x".into(),
            kind: Kind::Torrent,
            name: "pack".into(),
            dir: dir.path().into(),
            path: Some(pack.clone()),
            category: String::new(),
            size: 0,
            done: 0,
            status: Status::Done,
            error: None,
            quality: None,
            audio: None,
            site: String::new(),
            description: String::new(),
            referer: None,
            cookies: None,
            user_agent: None,
            added: 0,
            finished: None,
            resumable: true,
            response: String::new(),
            resume_reason: String::new(),
            browser_token: None,
            files: None,
            source: Some(src.clone()),
            owner: None,
            part: None,
            page: false,
        };
        remove_torrent_files(&j);
        assert!(!pack.join("a.txt").exists() && !pack.join("sub/b.txt").exists());
        assert!(pack.join("notes.txt").exists() && pack.join("sub/mine.doc").exists(), "unrelated files removed");
        // Once only its own files are left, the folders go too.
        std::fs::write(pack.join("a.txt"), b"x").unwrap();
        std::fs::write(pack.join("sub/b.txt"), b"x").unwrap();
        std::fs::remove_file(pack.join("notes.txt")).unwrap();
        std::fs::remove_file(pack.join("sub/mine.doc")).unwrap();
        j.part = Some(pack.clone());
        remove_torrent_files(&j);
        assert!(!pack.exists());
        assert!(src.exists() && dir.path().exists());
    }

    #[test]
    fn reads_scoped_cookies_from_the_session_file() {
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
        let c = credentials_from(Some(&path));
        let header = |u: &str| c.cookie_header(&url::Url::parse(u).unwrap()).unwrap_or_default();
        let has = |u: &str, n: &str| header(u).split("; ").any(|p| p.starts_with(n));
        assert!(has("https://example.org/account/file", "session=") && has("https://example.org/account/file", "language="));
        for u in ["http://example.org/account", "https://sub.example.org/account", "https://example.org/accounts"] {
            assert!(!has(u, "session=") && has(u, "language="), "{u}");
        }
        assert!(header("https://otherexample.org/account").is_empty());
        assert!(!has("https://example.org/", "stale="));
        assert!(credentials_from(None).cookie_header(&url::Url::parse("https://example.org/").unwrap()).is_none());
    }
}
