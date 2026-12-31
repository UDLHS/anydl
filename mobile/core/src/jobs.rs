use crate::pieces::{self, Pieces};
use anydl::{
    auth::Credentials,
    engine::{self, Global, Live, Options, RateLimiter},
    meta,
    probe, resolve, safety,
    torrent::{self, Torrents},
};
use anyhow::{anyhow, bail, Context, Result};
use indicatif::ProgressBar;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, USER_AGENT};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst},
        Arc, Mutex,
    },
    time::Duration,
};
use tokio::sync::{Notify, OnceCell};

const BROWSER: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const AT_ONCE: usize = 3;
/// Fewer than on a PC: phones have less memory and slower storage.
const CONNECTIONS: usize = 16;
/// How often links are looked up again before the user has to ask for it.
const RENEW: u8 = 3;
/// Pieces of the progress strip of a file. Torrents bring their own.
const STRIP: u64 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    File,
    Torrent,
    Media,
    /// Every part is a picture of one post.
    Photos,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum State {
    /// A video of a playlist, or one whose links stopped working. The app
    /// looks up its links when its turn comes, because they expire, then
    /// answers `found`.
    Finding,
    /// Waiting for a turn, or running.
    Active,
    /// Starts by itself on Wi-Fi.
    Waiting,
    /// All parts are here. The app joins them, then answers `merged`.
    Merging,
    Paused,
    Done,
    Failed,
}

/// One stream of a video, or one picture, as yt-dlp describes it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Part {
    url: String,
    ext: String,
    #[serde(default)]
    headers: HashMap<String, String>,
    #[serde(default)]
    cookies: Option<String>,
    #[serde(default)]
    chunk: Option<u64>,
    /// None: one plain file.
    #[serde(default)]
    pieces: Option<Pieces>,
    #[serde(default)]
    size: u64,
    /// The finished file.
    #[serde(default)]
    path: Option<PathBuf>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Job {
    id: u64,
    kind: Kind,
    name: String,
    /// The link, or a saved .torrent file.
    source: String,
    state: State,
    size: u64,
    done: u64,
    error: Option<String>,
    /// The final file or folder.
    path: Option<PathBuf>,
    /// The download has reserved its file, so continuing may write to it.
    started: bool,
    parts: Vec<Part>,
    /// Some(true): only on Wi-Fi. Some(false): on any network. None: as set.
    #[serde(default)]
    wifi: Option<bool>,
    /// The torrent's picked files. None: all of them.
    #[serde(default)]
    only: Option<Vec<usize>>,
    /// The app can look up `source` again when a link stops working.
    #[serde(default)]
    again: bool,
    /// The links stopped working: look them up before going on.
    #[serde(default)]
    stale: bool,
    /// How often that happened by itself.
    #[serde(default)]
    renewed: u8,
    /// What the app wants to remember, such as the site. Not used here.
    #[serde(default)]
    info: Value,
    /// When it finished, in milliseconds since 1970.
    #[serde(default)]
    finished: u64,
    /// The progress strip as it was when the download stopped.
    #[serde(default)]
    strip: Vec<u8>,
}

impl Job {
    /// What a job that may go on does next.
    fn next(&self) -> State {
        if self.kind == Kind::Media && (self.parts.is_empty() || self.stale) { State::Finding } else { State::Active }
    }

    /// Goes on with new links. What is finished stays.
    fn renew(&mut self, parts: Vec<Part>) {
        self.stale = false;
        let fits = parts.len() == self.parts.len()
            && parts.iter().zip(&self.parts).all(|(a, b)| a.ext == b.ext && a.pieces.is_some() == b.pieces.is_some());
        let old = std::mem::replace(&mut self.parts, parts);
        let whole = !self.joined();
        for (new, old) in self.parts.iter_mut().zip(old).filter(|_| fits) {
            if old.path.is_some() {
                *new = old;
            } else if whole && !url::Url::parse(&new.url).is_ok_and(|u| meta::same_video(&old.url, &u)) {
                // The engine can't be sure that it is the same file, and would
                // leave the half one in the user's folder.
                if let Some(path) = self.path.take() {
                    forget_half(&path);
                }
            }
        }
    }

    /// The app has to turn the parts into one file.
    fn joined(&self) -> bool {
        self.kind == Kind::Media && (self.parts.len() == 2 || self.parts.iter().any(|p| p.pieces.is_some()))
    }

    /// The size of everything, now that the part being fetched says `total`.
    fn expected(&self, before: u64, total: u64) -> u64 {
        if self.parts.iter().all(|p| p.pieces.is_none()) {
            return self.size.max(before + total);
        }
        // Only a guess for pieces, which gets better and may shrink.
        let later: u64 = self.parts.iter().filter(|p| p.path.is_none()).skip(1).map(|p| p.size).sum();
        before + total + later
    }
}

/// What the phone is connected to, and what the user allows.
#[derive(Clone, Copy, Default)]
struct Network {
    wifi: bool,
    only_wifi: bool,
}

impl Network {
    fn holds(self, job: &Job) -> bool {
        !self.wifi && job.wifi.unwrap_or(self.only_wifi)
    }
}

/// How many downloads run at once. The user may change it at any time.
struct Turns {
    /// Running now, and the most allowed.
    count: Mutex<(usize, usize)>,
    freed: Notify,
}

/// A place among the running downloads, given back when dropped.
struct Turn<'a>(&'a Turns);

impl Turns {
    fn new(most: usize) -> Turns {
        Turns { count: Mutex::new((0, most)), freed: Notify::new() }
    }

    fn allow(&self, most: usize) {
        self.count.lock().unwrap().1 = most.max(1);
        self.freed.notify_waiters();
    }

    async fn take(&self) -> Turn<'_> {
        loop {
            // Registered before looking, so nothing is missed in between.
            let freed = self.freed.notified();
            tokio::pin!(freed);
            freed.as_mut().enable();
            {
                let mut count = self.count.lock().unwrap();
                if count.0 < count.1 {
                    count.0 += 1;
                    return Turn(self);
                }
            }
            freed.await;
        }
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.count.lock().unwrap().0 -= 1;
        self.0.freed.notify_waiters();
    }
}

struct Inner {
    /// The app's private folder.
    files: PathBuf,
    /// Finished downloads.
    out: PathBuf,
    /// Parts of videos that still need joining, one folder per job.
    work: PathBuf,
    jobs: Mutex<Vec<Job>>,
    /// Jobs with a task, including ones that are just stopping.
    running: Mutex<HashMap<u64, Arc<Live>>>,
    torrents: OnceCell<Torrents>,
    turns: Turns,
    global: Global,
    /// Bytes per second, 0 = no limit. Torrents have their own limiter.
    limit: AtomicU64,
    /// Cookies of the sites the user signed in to. Kept in memory only: the
    /// app's browser is what remembers them.
    sites: Mutex<Credentials>,
    /// Unknown until the app's first `network` message; nothing runs before it.
    network: Mutex<Option<Network>>,
    connections: AtomicUsize,
}

pub struct Core {
    inner: Arc<Inner>,
    // Several threads: the engine moves its disk writes off the network ones.
    runtime: tokio::runtime::Runtime,
}

impl Core {
    /// Load the saved list. What was running when the app stopped continues
    /// once the app says what network there is (`network`).
    pub fn open(files: &Path, out: &Path, work: &Path) -> Result<Core> {
        std::fs::create_dir_all(files)?;
        let saved = files.join("jobs.json");
        let jobs: Vec<Job> = match std::fs::read(&saved) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(jobs) => jobs,
                // Keep the unreadable list instead of writing over it.
                Err(_) => {
                    std::fs::rename(&saved, files.join("jobs.damaged.json"))?;
                    vec![]
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
            Err(e) => return Err(e).context("couldn't read the download list"),
        };
        let core = Core {
            inner: Arc::new(Inner {
                files: files.into(),
                out: out.into(),
                work: work.into(),
                jobs: Mutex::new(jobs),
                running: Default::default(),
                torrents: OnceCell::new(),
                turns: Turns::new(AT_ONCE),
                global: Global { limiter: Some(Arc::new(RateLimiter::new(0))), ..Global::new(CONNECTIONS * 2, None) },
                limit: AtomicU64::new(0),
                sites: Default::default(),
                network: Mutex::new(None),
                connections: AtomicUsize::new(CONNECTIONS),
            }),
            runtime: tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build()?,
        };
        Ok(core)
    }

    /// One JSON message in, one JSON answer out: `{"ok": ...}` or `{"error": "..."}`.
    /// `inspect` waits for the network; everything else returns at once.
    pub fn call(&self, message: &str) -> String {
        let answer = match serde_json::from_str::<Value>(message).map_err(Into::into).and_then(|m| self.handle(&m)) {
            Ok(v) => json!({ "ok": v }),
            Err(e) => json!({ "error": format!("{e:#}") }),
        };
        answer.to_string()
    }

    fn handle(&self, m: &Value) -> Result<Value> {
        let id = || m["id"].as_u64().context("which download?");
        match m["do"].as_str().unwrap_or_default() {
            "inspect" => self.runtime.block_on(self.inner.inspect(m["text"].as_str().unwrap_or_default())),
            "add" => self.add(m),
            "list" => Ok(self.inner.list()),
            "pause" => self.inner.pause(id()?).map(|_| Value::Null),
            "resume" => self.resume(id()?).map(|_| Value::Null),
            "remove" => self.inner.remove(id()?, m["files"] == true).map(|_| Value::Null),
            "network" => self.network(Network { wifi: m["wifi"] == true, only_wifi: m["only_wifi"] == true }).map(|_| Value::Null),
            "connections" => {
                let n = m["count"].as_u64().context("how many?")?.clamp(1, 2 * CONNECTIONS as u64);
                self.inner.connections.store(n as usize, SeqCst);
                Ok(Value::Null)
            }
            "at_once" => {
                self.inner.turns.allow(m["count"].as_u64().context("how many?")?.clamp(1, 10) as usize);
                Ok(Value::Null)
            }
            "speed_limit" => {
                let limit = m["bytes"].as_u64().context("how fast?")?;
                self.inner.limit.store(limit, SeqCst);
                if let Some(l) = &self.inner.global.limiter {
                    l.set(limit);
                }
                if let Some(t) = self.inner.torrents.get() {
                    t.set_limit(Some(limit));
                }
                Ok(Value::Null)
            }
            // What a `Finding` job is.
            "found" => {
                let (parts, name) = media(Kind::Media, m)?;
                self.inner.change(id()?, |j| {
                    // Only once, and it may have been paused meanwhile.
                    if j.kind == Kind::Media && (j.parts.is_empty() || j.stale) && j.state != State::Done {
                        if j.stale {
                            j.renew(parts);
                        } else {
                            j.parts = parts;
                            j.name = file_name(&name);
                            j.size = m["size"].as_u64().unwrap_or(0);
                        }
                        j.info = m["info"].clone();
                        if j.state == State::Finding {
                            j.state = State::Active;
                        }
                    }
                })?;
                self.settle().map(|_| Value::Null)
            }
            // All sign-ins at once, as a cookies.txt.
            "cookies" => {
                *self.inner.sites.lock().unwrap() = Credentials::from_netscape(m["text"].as_str().unwrap_or_default());
                Ok(Value::Null)
            }
            "merged" => {
                let id = id()?;
                let path = m["path"].as_str().context("no file")?;
                self.inner.change(id, |j| {
                    j.state = State::Done;
                    j.finished = now();
                    j.path = Some(path.into());
                    // The file on the phone is what counts, not the two parts.
                    j.size = std::fs::metadata(path).map_or(j.size, |m| m.len());
                    j.done = j.size;
                    j.parts.clear();
                })?;
                let _ = std::fs::remove_dir_all(self.inner.work.join(id.to_string()));
                Ok(Value::Null)
            }
            "failed" => {
                let why = m["error"].as_str().unwrap_or("failed").to_string();
                self.inner.change(id()?, |j| {
                    j.state = State::Failed;
                    j.error = Some(why);
                })?;
                Ok(Value::Null)
            }
            other => bail!("unknown message {other:?}"),
        }
    }

    fn add(&self, m: &Value) -> Result<Value> {
        let kind: Kind = serde_json::from_value(m["kind"].clone()).context("unknown kind of download")?;
        let (parts, name) = media(kind, m)?;
        let source = m["source"].as_str().filter(|s| !s.is_empty()).context("no link")?.to_string();
        let only: Option<Vec<usize>> = serde_json::from_value(m["only"].clone()).context("bad file list")?;
        if only.as_ref().is_some_and(|o| o.is_empty()) {
            bail!("no files picked");
        }
        let id = {
            let mut jobs = self.inner.jobs.lock().unwrap();
            let id = jobs.iter().map(|j| j.id + 1).max().unwrap_or(0).max(now());
            jobs.push(Job {
                id,
                kind,
                name: file_name(&name),
                source,
                // `settle` decides.
                state: State::Active,
                size: m["size"].as_u64().unwrap_or(0),
                done: 0,
                error: None,
                path: None,
                started: false,
                parts,
                wifi: m["wifi"].as_bool(),
                only,
                again: kind == Kind::Media && (m["later"] == true || m["again"] == true),
                stale: false,
                renewed: 0,
                info: m["info"].clone(),
                finished: 0,
                strip: vec![],
            });
            self.inner.save(&jobs)?;
            id
        };
        self.settle()?;
        Ok(json!(id))
    }

    fn resume(&self, id: u64) -> Result<()> {
        let mut merge = false;
        self.inner.change(id, |j| {
            // Starting one that waits means: don't wait.
            if j.state == State::Waiting {
                j.wifi = Some(false);
            }
            if matches!(j.state, State::Paused | State::Failed) {
                merge = j.joined() && j.parts.iter().all(|p| p.path.is_some());
                j.stale |= !merge && j.again && j.state == State::Failed;
                j.renewed = 0;
                j.state = if merge { State::Merging } else { j.next() };
                j.error = None;
            }
        })?;
        self.settle()
    }

    fn network(&self, now: Network) -> Result<()> {
        *self.inner.network.lock().unwrap() = Some(now);
        self.settle()
    }

    /// Start or hold every job as the network allows.
    fn settle(&self) -> Result<()> {
        let Some(network) = *self.inner.network.lock().unwrap() else {
            return Ok(());
        };
        let (mut start, mut hold) = (vec![], vec![]);
        {
            let mut jobs = self.inner.jobs.lock().unwrap();
            let mut changed = false;
            for j in jobs.iter_mut().filter(|j| matches!(j.state, State::Finding | State::Active | State::Waiting)) {
                let state = if network.holds(j) { State::Waiting } else { j.next() };
                changed |= state != j.state;
                j.state = state;
                match state {
                    State::Active => start.push(j.id),
                    State::Waiting => hold.push(j.id),
                    _ => {}
                }
            }
            if changed {
                self.inner.save(&jobs)?;
            }
        }
        for id in hold {
            if let Some(live) = self.inner.running.lock().unwrap().get(&id) {
                live.cancel.store(true, SeqCst);
            }
        }
        for id in start {
            self.launch(id);
        }
        Ok(())
    }

    /// Give a job a task. One that is still stopping starts again by itself.
    fn launch(&self, id: u64) {
        let live = {
            let mut running = self.inner.running.lock().unwrap();
            if running.contains_key(&id) {
                return;
            }
            let live = Arc::new(Live::default());
            running.insert(id, live.clone());
            live
        };
        let inner = self.inner.clone();
        self.runtime.spawn(async move { inner.work_on(id, live).await });
    }
}

impl Inner {
    fn save(&self, jobs: &[Job]) -> Result<()> {
        let tmp = self.files.join("jobs.json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(jobs)?).context("couldn't save the download list")?;
        std::fs::rename(tmp, self.files.join("jobs.json")).context("couldn't save the download list")
    }

    fn change<T>(&self, id: u64, f: impl FnOnce(&mut Job) -> T) -> Result<T> {
        let mut jobs = self.jobs.lock().unwrap();
        let out = f(jobs.iter_mut().find(|j| j.id == id).context("that download is gone")?);
        self.save(&jobs)?;
        Ok(out)
    }

    fn job(&self, id: u64) -> Option<Job> {
        self.jobs.lock().unwrap().iter().find(|j| j.id == id).cloned()
    }

    fn list(&self) -> Value {
        let running = self.running.lock().unwrap().clone();
        let jobs = self.jobs.lock().unwrap();
        jobs.iter()
            .rev()
            .map(|j| {
                let live = running.get(&j.id).filter(|_| j.state == State::Active);
                let before: u64 = j.parts.iter().filter(|p| p.path.is_some()).map(|p| p.size).sum();
                let (mut done, mut size) = (j.done.max(before), j.size);
                if let Some(l) = live {
                    let total = l.total.load(SeqCst);
                    if total > 0 {
                        done = before + l.done.load(SeqCst);
                        size = j.expected(before, total);
                    }
                }
                json!({
                    "id": j.id, "name": j.name, "kind": j.kind, "state": j.state, "error": j.error,
                    "size": size, "done": done, "path": j.path,
                    "strip": strip(j, live.map(|l| &**l), size), "info": j.info, "finished": j.finished,
                    "speed": live.map_or(0, |l| l.speed.load(SeqCst)),
                    "connections": live.map_or(0, |l| l.conns.load(SeqCst)),
                    "stage": live.map(|l| l.stage.lock().unwrap().clone()).unwrap_or_default(),
                    // What the app needs to join a video.
                    "parts": if j.state == State::Merging { j.parts.iter().map(|p| json!(p.path)).collect() } else { vec![] },
                    "source": if j.state == State::Finding { &j.source } else { "" },
                    "out": self.out,
                })
            })
            .collect()
    }

    fn pause(&self, id: u64) -> Result<()> {
        self.change(id, |j| {
            if matches!(j.state, State::Finding | State::Active | State::Waiting) {
                j.state = State::Paused;
            }
        })?;
        if let Some(live) = self.running.lock().unwrap().get(&id) {
            live.cancel.store(true, SeqCst);
        }
        Ok(())
    }

    /// Take a job off the list. Unfinished files are deleted, except a
    /// torrent's. Those and finished ones only with `files`.
    fn remove(&self, id: u64, files: bool) -> Result<()> {
        let job = {
            let mut jobs = self.jobs.lock().unwrap();
            let at = jobs.iter().position(|j| j.id == id).context("that download is gone")?;
            let job = jobs.remove(at);
            self.save(&jobs)?;
            job
        };
        let running = self.running.lock().unwrap();
        match running.get(&id) {
            // Its task cleans up once it has let go of the files.
            Some(live) => live.cancel.store(true, SeqCst),
            None => {
                self.clean(&job);
                // The engine never starts a torrent over files that were there.
                if files && (job.state == State::Done || job.kind == Kind::Torrent && job.started) {
                    self.delete(&job)?;
                }
            }
        }
        Ok(())
    }

    /// Delete what a job saved, and nothing else.
    fn delete(&self, job: &Job) -> Result<()> {
        let Some(path) = &job.path else { return Ok(()) };
        // Folders are removed only when nothing else is left in them.
        let mut folders = vec![path.clone()];
        let files: Vec<PathBuf> = match job.kind {
            Kind::Photos if path.is_dir() => job.parts.iter().filter_map(|p| p.path.clone()).collect(),
            Kind::Torrent if path.is_dir() => {
                let saved = std::fs::read(&job.source).context("can't tell which files belong to this torrent")?;
                // Until it's done, scraps of the files that weren't picked are there too.
                let ours = |i: usize| job.state != State::Done || picked(job, i);
                let files: Vec<PathBuf> =
                    torrent::file_list(&saved)?.iter().filter(|f| ours(f.index)).map(|f| path.join(&f.path)).collect();
                folders.extend(files.iter().flat_map(|f| f.ancestors().skip(1)).map(PathBuf::from));
                files
            }
            _ => vec![path.clone()],
        };
        for file in files.iter().filter(|f| f.starts_with(path)) {
            match std::fs::remove_file(file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e).context("couldn't delete the file"),
                _ => {}
            }
        }
        folders.sort_by_key(|f| std::cmp::Reverse(f.components().count()));
        folders.dedup();
        for folder in folders.iter().filter(|f| f.starts_with(path)) {
            let _ = std::fs::remove_dir(folder);
        }
        Ok(())
    }

    fn clean(&self, job: &Job) {
        let _ = std::fs::remove_dir_all(self.work.join(job.id.to_string()));
        if job.kind == Kind::Torrent || job.state == State::Done {
            return;
        }
        if job.kind == Kind::Photos && job.parts.len() > 1 {
            // Only what this job saved; the folder goes when nothing else is in it.
            for part in job.parts.iter().filter_map(|p| p.path.as_ref()) {
                let _ = std::fs::remove_file(part);
            }
            if let Some(folder) = &job.path {
                let _ = std::fs::remove_dir(folder);
            }
            return;
        }
        if let Some(path) = &job.path {
            forget_half(path);
        }
    }

    /// Run a job until it ends, is paused or is removed.
    async fn work_on(self: Arc<Self>, id: u64, mut live: Arc<Live>) {
        loop {
            let Some(mut job) = self.job(id) else {
                self.running.lock().unwrap().remove(&id);
                return;
            };
            let result = self.attempt(&mut job, &live).await;
            let reserved = live.path.lock().unwrap().clone();

            // Decide what's next while `running` is locked, so a tap on
            // Resume either finds the task gone or is seen here.
            let mut running = self.running.lock().unwrap();
            let mut again = false;
            let kept = self.change(id, |j| {
                j.started |= reserved.is_some();
                let before: u64 = j.parts.iter().filter(|p| p.path.is_some()).map(|p| p.size).sum();
                let total = live.total.load(SeqCst);
                let size = if total > 0 { j.expected(before, total) } else { j.size };
                j.strip = strip(j, Some(&live), size);
                j.done = j.done.max(before);
                if total > 0 {
                    j.done = before + live.done.load(SeqCst);
                    j.size = size;
                }
                match result {
                    Ok(Some(path)) => {
                        j.state = State::Done;
                        j.finished = now();
                        let folder = if before > 0 { before } else { j.size };
                        j.size = std::fs::metadata(&path).ok().filter(|m| m.is_file()).map_or(folder, |m| m.len());
                        j.done = j.size;
                        j.path = Some(path);
                        // Not needed any more, and cookies are secrets.
                        for p in &mut j.parts {
                            p.headers.clear();
                            p.cookies = None;
                        }
                    }
                    Ok(None) => {
                        j.state = State::Merging;
                        j.size = before;
                    }
                    Err(e) => {
                        if j.parts.len() < 2 {
                            j.path = reserved.clone().or(j.path.take());
                        }
                        if engine::is_paused(&e) {
                            again = j.state == State::Active;
                        } else if j.again && j.renewed < RENEW {
                            // Links expire, and many belong to one network: the
                            // phone may have gone from mobile data to Wi-Fi.
                            j.renewed += 1;
                            j.stale = true;
                            if j.state == State::Active {
                                j.state = State::Finding;
                            }
                        } else {
                            j.state = State::Failed;
                            j.error = Some(format!("{e:#}"));
                        }
                    }
                }
            });
            if again {
                live = Arc::new(Live::default());
                running.insert(id, live.clone());
                continue;
            }
            running.remove(&id);
            if kept.is_err() && self.job(id).is_none() {
                // The picture that was arriving belongs to the job as well.
                if job.parts.len() > 1 {
                    let half = Job { kind: Kind::File, path: reserved, parts: vec![], ..job.clone() };
                    self.clean(&half);
                } else {
                    job.path = reserved.or(job.path);
                }
                self.clean(&job);
            }
            return;
        }
    }

    /// The finished file, or None when the app has to join the parts.
    async fn attempt(&self, job: &mut Job, live: &Arc<Live>) -> Result<Option<PathBuf>> {
        live.set_stage("Waiting");
        let _turn = tokio::select! {
            t = self.turns.take() => t,
            _ = cancelled(live) => return Err(engine::Paused.into()),
        };
        std::fs::create_dir_all(&self.out).context("can't use the download folder")?;
        match job.kind {
            Kind::File => self.file(job, live).await.map(Some),
            Kind::Torrent => self.torrent(job, live).await.map(Some),
            Kind::Media => self.media(job, live).await,
            Kind::Photos => self.photos(job, live).await.map(Some),
        }
    }

    fn options(&self, job: &Job, live: &Arc<Live>) -> Options {
        Options {
            max_conns: self.connections.load(SeqCst),
            start_conns: self.connections.load(SeqCst).min(4),
            user_agent: BROWSER.into(),
            owner: Some(format!("phone-{}", job.id)),
            live: Some(live.clone()),
            ..Default::default()
        }
    }

    async fn file(&self, job: &Job, live: &Arc<Live>) -> Result<PathBuf> {
        live.set_stage("Connecting");
        let client = engine::make_client(BROWSER, None)?;
        let (headers, credentials) = (HeaderMap::new(), self.sign_in(&job.source));
        let (info, opened) = tokio::select! {
            r = probe::open(&client, &job.source, &headers, &credentials, BROWSER) => r?,
            _ = cancelled(live) => return Err(engine::Paused.into()),
        };
        if probe::is_html_type(info.content_type.as_deref()) {
            bail!("the server sent a web page instead of the file (link expired or login needed)");
        }
        live.set_stage("Downloading");
        let bar = ProgressBar::hidden();
        let options = Options { credentials, ..self.options(job, live) };
        let out =
            engine::download_opened(&client, &info, opened, &self.out, Some(&job.name), &options, &self.global, &bar).await?;
        Ok(out.path)
    }

    /// The user's cookies for this link, if they signed in there. Others get
    /// none, which also keeps mirrors and shared connections for them.
    fn sign_in(&self, link: &str) -> Credentials {
        let sites = self.sites.lock().unwrap().clone();
        match url::Url::parse(link) {
            Ok(link) if sites.cookie_header(&link).is_some() => sites,
            _ => Credentials::default(),
        }
    }

    async fn torrents(&self) -> Result<&Torrents> {
        // No router port: phones are mostly on mobile data or others' Wi-Fi.
        let state = self.files.join("torrents");
        let torrents = self.torrents.get_or_try_init(|| Torrents::new(&state, &self.out, false)).await?;
        torrents.set_limit(Some(self.limit.load(SeqCst)));
        Ok(torrents)
    }

    async fn torrent(&self, job: &Job, live: &Arc<Live>) -> Result<PathBuf> {
        let torrents = self.torrents().await?;
        let download = torrents.download(&job.source, &self.out, job.only.clone(), !job.started, live.clone());
        // Remember at once that it has begun: after a crash it must continue
        // its own files instead of refusing them.
        let remember = async {
            while live.path.lock().unwrap().is_none() {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            let _ = self.change(job.id, |j| j.started = true);
            std::future::pending::<()>().await
        };
        let path = tokio::select! {
            r = download => r?,
            _ = remember => unreachable!(),
        };
        // After a pause the engine can't tell its scraps of the files that
        // weren't picked from the user's. They are its own: a new torrent
        // never starts in a folder that exists.
        if job.only.is_some() && path.is_dir() {
            for f in torrent::file_list(&std::fs::read(&job.source)?)?.iter().filter(|f| !picked(job, f.index)) {
                let file = path.join(&f.path);
                let _ = std::fs::remove_file(&file);
                for folder in file.ancestors().skip(1).take_while(|p| *p != path) {
                    let _ = std::fs::remove_dir(folder);
                }
            }
        }
        Ok(path)
    }

    async fn media(&self, job: &mut Job, live: &Arc<Live>) -> Result<Option<PathBuf>> {
        let joined = job.joined();
        let both = job.parts.len() == 2;
        for i in 0..job.parts.len() {
            if job.parts[i].path.is_some() {
                continue;
            }
            live.set_stage(match (both, i) {
                (false, _) => "Downloading",
                (true, 0) => "Downloading video",
                (true, _) => "Downloading sound",
            });
            // What is joined later stays out of the user's folder, so it isn't seen there half done.
            let (dir, name) = if joined {
                (self.work.join(job.id.to_string()), format!("{i}.{}", probe::sanitize_filename(&job.parts[i].ext)))
            } else {
                (self.out.clone(), job.name.clone())
            };
            let part = job.parts[i].clone();
            let path = tokio::select! {
                r = self.part(job, &part, &dir, &name, live) => r?,
                // The engine saves its progress itself once it is downloading.
                _ = async { cancelled(live).await; tokio::time::sleep(Duration::from_secs(20)).await } => return Err(engine::Paused.into()),
            };
            if !joined {
                return Ok(Some(path));
            }
            let size = std::fs::metadata(&path).map_or(part.size, |m| m.len());
            job.parts[i].size = size;
            job.parts[i].path = Some(path.clone());
            // Saved before the next part, so it isn't fetched twice.
            self.change(job.id, |j| {
                j.parts[i].size = size;
                j.parts[i].path = Some(path);
            })?;
            live.total.store(0, SeqCst);
            *live.path.lock().unwrap() = None;
        }
        Ok(None)
    }

    /// One picture goes straight into the download folder; more get their own.
    async fn photos(&self, job: &mut Job, live: &Arc<Live>) -> Result<PathBuf> {
        let count = job.parts.len();
        let folder = match &job.path {
            _ if count == 1 => self.out.clone(),
            Some(folder) => folder.clone(),
            None => {
                let folder = new_folder(&self.out, &job.name)?;
                self.change(job.id, |j| j.path = Some(folder.clone()))?;
                job.path = Some(folder.clone());
                folder
            }
        };
        for i in 0..count {
            if job.parts[i].path.is_some() {
                continue;
            }
            live.set_stage(format!("Downloading picture {} of {count}", i + 1));
            let part = job.parts[i].clone();
            let ext = probe::sanitize_filename(&part.ext);
            let name = if count == 1 { format!("{}.{ext}", job.name) } else { format!("{:02}.{ext}", i + 1) };
            let path = tokio::select! {
                r = self.part(job, &part, &folder, &name, live) => r?,
                _ = async { cancelled(live).await; tokio::time::sleep(Duration::from_secs(20)).await } => return Err(engine::Paused.into()),
            };
            let size = std::fs::metadata(&path).map_or(0, |m| m.len());
            self.change(job.id, |j| {
                j.parts[i].size = size;
                j.parts[i].path = Some(path.clone());
            })?;
            job.parts[i].path = Some(path.clone());
            live.total.store(0, SeqCst);
            *live.path.lock().unwrap() = None;
            if count == 1 {
                return Ok(path);
            }
        }
        Ok(folder)
    }

    /// One stream, with the headers and cookies the site expects.
    async fn part(&self, job: &Job, part: &Part, dir: &Path, name: &str, live: &Arc<Live>) -> Result<PathBuf> {
        let link = url::Url::parse(&part.url).context("bad media link")?;
        let mut headers = HeaderMap::new();
        for (k, v) in &part.headers {
            headers.insert(HeaderName::from_bytes(k.as_bytes())?, HeaderValue::from_str(v)?);
        }
        let credentials = Credentials::take_from(&mut headers)
            .merge(&part.cookies.as_deref().map(|c| Credentials::from_set_cookie_list(c, &link)).unwrap_or_default());
        let agent = headers.get(USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or(BROWSER).to_string();
        if let Some(list) = &part.pieces {
            let source = pieces::Source {
                link: &link, pieces: list, headers, credentials, agent: &agent, size: part.size, at_once: self.connections.load(SeqCst),
            };
            return pieces::download(&source, &dir.join(name), &self.global, live).await;
        }
        let client = engine::make_client(&agent, None)?;
        let info = probe::probe_auth(&client, &part.url, &headers, &credentials, &agent)
            .await
            .context("the video link no longer works; share the video again")?;
        if probe::is_html_type(info.content_type.as_deref()) {
            bail!("the site sent a web page instead of the video");
        }
        let mut options = Options { headers, credentials, user_agent: agent, ..self.options(job, live) };
        if let Some(chunk) = part.chunk {
            options.max_chunk = chunk;
        }
        let out = engine::download(&client, &info, dir, Some(name), &options, &self.global, &ProgressBar::hidden()).await?;
        Ok(out.path)
    }

    /// What a shared or pasted text leads to. `page` means yt-dlp should look.
    async fn inspect(&self, text: &str) -> Result<Value> {
        let text = text.trim();
        let link = match resolve::extract_links(text).into_iter().next() {
            Some(link) => link,
            // An info hash, or a .torrent file opened with the app.
            None if torrent::is_torrent(text) => text.to_string(),
            None => bail!("there is no link in that text"),
        };
        if torrent::is_torrent(&link) {
            return self.inspect_torrent(&link).await;
        }
        let page = json!({ "kind": "page", "source": link });
        if resolve::is_media_site(&link) {
            return Ok(page);
        }
        let client = engine::make_client(BROWSER, None)?;
        let info = probe::probe_auth(&client, &link, &HeaderMap::new(), &self.sign_in(&link), BROWSER).await?;
        match resolve::classify(info) {
            resolve::Kind::Torrent(_) => self.inspect_torrent(&link).await,
            resolve::Kind::Direct(info) => Ok(json!({
                "kind": "file", "source": link, "name": info.filename, "size": info.total,
                "resumable": info.ranges && info.validator().is_some(),
            })),
            _ => Ok(page),
        }
    }

    async fn inspect_torrent(&self, link: &str) -> Result<Value> {
        let info = self.torrents().await?.inspect(link).await?;
        // Kept, so starting doesn't have to ask other peers again.
        let dir = self.files.join("torrents");
        std::fs::create_dir_all(&dir)?;
        if info.info_hash.is_empty() || !info.info_hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(anyhow!("this torrent has no usable ID"));
        }
        let saved = dir.join(format!("{}.torrent", info.info_hash));
        std::fs::write(&saved, &info.torrent_bytes)?;
        Ok(json!({
            "kind": "torrent", "source": saved, "name": info.name, "size": info.total,
            "files": info.files.iter().map(|f| json!({ "index": f.index, "name": f.path, "size": f.size })).collect::<Vec<_>>(),
        }))
    }
}

/// Deletes what the engine has of an unfinished file.
fn forget_half(path: &Path) {
    for suffix in [".anydl-part", ".anydl"] {
        let mut p = path.as_os_str().to_owned();
        p.push(suffix);
        let _ = std::fs::remove_file(p);
    }
}

/// The parts and name of what a site offers. The site chooses the names, and
/// "funny.apk" would open as an app.
fn media(kind: Kind, m: &Value) -> Result<(Vec<Part>, String)> {
    let mut parts: Vec<Part> = match kind {
        // Of a playlist: they are found later.
        Kind::Media if m["later"] == true => vec![],
        Kind::Media | Kind::Photos => serde_json::from_value(m["parts"].clone())?,
        _ => vec![],
    };
    if parts.is_empty() && kind == Kind::Photos || kind == Kind::Media && m["later"] != true && !matches!(parts.len(), 1 | 2) {
        bail!("nothing to download was found");
    }
    let mut name = m["name"].as_str().unwrap_or("download").to_string();
    for part in &mut parts {
        part.ext = safety::media_ext(&part.ext, if kind == Kind::Photos { "jpg" } else { "mp4" }).into();
    }
    if kind == Kind::Media && safety::media_ext(name.rsplit_once('.').map_or("", |(_, e)| e), "").is_empty() {
        name.push_str(".mp4");
    }
    Ok((parts, name))
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// How full each stretch of the download is, in percent, for the strip.
fn strip(job: &Job, live: Option<&Live>, size: u64) -> Vec<u8> {
    if job.kind == Kind::Photos {
        return job.parts.iter().map(|p| if p.path.is_some() { 100 } else { 0 }).collect();
    }
    let Some(live) = live else { return job.strip.clone() };
    if job.kind == Kind::Torrent {
        let pieces = live.pieces.lock().unwrap().clone();
        return if pieces.is_empty() { job.strip.clone() } else { pieces };
    }
    let segs = live.segs.lock().unwrap();
    if segs.is_empty() || size == 0 {
        return job.strip.clone();
    }
    // The sound of a video comes after its picture.
    let before: u64 = job.parts.iter().filter(|p| p.path.is_some()).map(|p| p.size).sum();
    let mut have: Vec<(u64, u64)> = segs.iter().map(|&[start, _, pos]| (before + start, before + pos)).collect();
    have.push((0, before));
    (0..STRIP)
        .map(|n| {
            let (from, to) = (n * size / STRIP, (n + 1) * size / STRIP);
            let got: u64 = have.iter().map(|&(a, b)| b.min(to).saturating_sub(a.max(from))).sum();
            (got * 100 / (to - from).max(1)).min(100) as u8
        })
        .collect()
}

/// A safe name that fits. Android allows 255 bytes, and one Sinhala or Tamil
/// letter takes three. The rest is room for " (1)" and ".anydl-part".
fn file_name(name: &str) -> String {
    const MOST: usize = 220;
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && (1..=10).contains(&ext.len()) && !ext.contains(' ') => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    let mut end = stem.len().min(MOST - ext.len());
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    probe::sanitize_filename(&format!("{}{ext}", stem[..end].trim_end()))
}

/// Makes "name", or "name (1)" and so on when that is taken.
fn new_folder(parent: &Path, name: &str) -> Result<PathBuf> {
    for i in 0.. {
        let folder = parent.join(if i == 0 { name.to_string() } else { format!("{name} ({i})") });
        match std::fs::create_dir(&folder) {
            Ok(()) => return Ok(folder),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e).context("can't create a folder for the pictures"),
        }
    }
    unreachable!()
}

pub(crate) async fn cancelled(live: &Live) {
    while !live.cancelled() {
        tokio::time::sleep(Duration::from_millis(75)).await;
    }
}

/// Whether the user wants this file of a torrent.
fn picked(job: &Job, index: usize) -> bool {
    job.only.as_ref().is_none_or(|o| o.contains(&index))
}
