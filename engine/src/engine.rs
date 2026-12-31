//! The segmented download engine.
//!
//! * Dynamic segmentation: a free connection takes an unclaimed
//!   range, or splits the range that will finish *last* (slow connections
//!   get most of their remainder taken away).
//! * Adaptive connection count: starts small, keeps adding connections while
//!   total speed keeps rising, stops at the plateau. AIMD back-off on 429/503.
//! * Several files at once share one global connection budget and an
//!   optional global speed limit.
//! * Connections are spread across all of the server's IP addresses.
//! * Writes straight into the final file at each range's offset (sparse file,
//!   no zero-fill stall), so there is no "assembling" step at the end.
//! * Crash-safe resume via the `.anydl` sidecar.

use crate::meta::{Meta, Seg};
use crate::probe::{exact_range, identity, ProbeInfo};
use anyhow::{anyhow, bail, Context, Result};
use futures_util::StreamExt;
use indicatif::{HumanBytes, ProgressBar, ProgressStyle};
use reqwest::{
    header::{CONTENT_RANGE, RANGE},
    Client, StatusCode,
};
use std::{
    collections::HashSet,
    fs::{File, OpenOptions},
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// Bytes buffered per connection before one disk write.
const FLUSH: usize = 1 << 20;
/// Longest time received bytes wait in memory before being written.
const FLUSH_EVERY: Duration = Duration::from_secs(1);
/// Progress is checkpointed (data synced, then the sidecar) at most this often...
const SAVE_EVERY: Duration = Duration::from_secs(1);
/// ...and at least this often while anything changes.
const SAVE_IDLE: Duration = Duration::from_secs(4);
const READ_TIMEOUT: Duration = Duration::from_secs(12);
// A range can be retried cheaply. A full response may be the only copy.
const STREAM_TIMEOUT: Duration = Duration::from_secs(120);
/// Each request asks for about this many seconds of data at the connection's
/// current speed, then the connection is reused for the next request.
const CHUNK_SECS: f64 = 4.0;
const FIRST_CHUNK: u64 = 2 << 20;
const MIN_CHUNK: u64 = 512 << 10;
const MAX_CHUNK: u64 = 64 << 20;
/// Don't split a range whose connection will finish within this many seconds.
const STEAL_MIN_SECS: f64 = 3.0;
const MAX_RETRIES: u32 = 8;
/// Give up (progress saved, resumable) after this long with no data at all.
const STALL_LIMIT: Duration = Duration::from_secs(60);
const MAX_IPS: usize = 4;

#[derive(Clone, Debug)]
pub struct Options {
    pub max_conns: usize,
    pub start_conns: usize,
    pub adaptive: bool,
    /// Never split a range into pieces smaller than this.
    pub min_piece: u64,
    /// The identity the server accepted while probing.
    pub user_agent: String,
    /// Spread connections across the server's IP addresses.
    pub multi_ip: bool,
    /// Extra request headers (Referer, Cookie, ...) sent with every request.
    pub headers: reqwest::header::HeaderMap,
    /// Largest single request. Some sites (YouTube) throttle big ones.
    pub max_chunk: u64,
    /// Live view and pause switch for the desktop app.
    pub live: Option<Arc<Live>>,
    /// Also download from mirrors of the file when the site lists them.
    pub mirrors: bool,
    /// Cookies (scoped) and bound credentials. Cookie/Authorization headers
    /// in `headers` are treated as bound credentials too.
    pub credentials: crate::auth::Credentials,
    /// Who owns the partial file (the app's job id). A partial owned by
    /// someone else is never reused.
    pub owner: Option<String>,
}

/// What a GUI needs to draw a download, updated twice a second, plus the
/// pause switch it can flip.
#[derive(Debug, Default)]
pub struct Live {
    pub total: AtomicU64,
    pub done: AtomicU64,
    /// Bytes per second.
    pub speed: AtomicU64,
    pub conns: AtomicUsize,
    /// Each range as [start, end, pos].
    pub segs: Mutex<Vec<[u64; 3]>>,
    /// Torrents: how full each stretch of the picked files is, in percent.
    /// Pieces arrive in any order, which `segs` can't show.
    pub pieces: Mutex<Vec<u8>>,
    /// What's happening, e.g. "Downloading video" or "Merging".
    pub stage: Mutex<String>,
    /// Set to pause: workers stop, progress is saved, download() returns [`Paused`].
    pub cancel: AtomicBool,
    /// Hold a non-resumable response open while the app is running.
    pub hold: AtomicBool,
    /// The output path this download reserved (its partial file is this
    /// plus `.anydl-part`, its sidecar this plus `.anydl`).
    pub path: Mutex<Option<PathBuf>>,
}

impl Live {
    pub fn cancelled(&self) -> bool {
        self.cancel.load(SeqCst)
    }
    pub fn set_stage(&self, s: impl Into<String>) {
        *self.stage.lock().unwrap() = s.into();
    }
    fn publish(&self, total: Option<u64>, done: u64, speed: f64, conns: usize) {
        self.total.store(total.unwrap_or(0), SeqCst);
        self.done.store(done, SeqCst);
        self.speed.store(speed.max(0.0) as u64, SeqCst);
        self.conns.store(conns, SeqCst);
    }
}

/// The download was paused on purpose (progress saved where possible).
#[derive(Debug)]
pub struct Paused;
impl std::fmt::Display for Paused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("paused")
    }
}
impl std::error::Error for Paused {}

pub fn is_paused(e: &anyhow::Error) -> bool {
    e.downcast_ref::<Paused>().is_some()
}

impl Default for Options {
    fn default() -> Self {
        Options {
            max_conns: 32,
            start_conns: 8,
            adaptive: true,
            min_piece: 512 << 10,
            user_agent: String::new(),
            multi_ip: true,
            headers: Default::default(),
            max_chunk: MAX_CHUNK,
            live: None,
            mirrors: true,
            credentials: Default::default(),
            owner: None,
        }
    }
}

/// Shared by every download running at the same time.
#[derive(Clone)]
pub struct Global {
    pub conns: Arc<Semaphore>,
    pub limiter: Option<Arc<RateLimiter>>,
}

impl Global {
    pub fn new(total_conns: usize, limit_bps: Option<u64>) -> Self {
        Global {
            conns: Arc::new(Semaphore::new(total_conns.max(1))),
            limiter: limit_bps.filter(|&b| b > 0).map(|b| Arc::new(RateLimiter::new(b))),
        }
    }
}

/// Token bucket shared by all connections of all downloads.
pub struct RateLimiter {
    /// Bytes per second. 0 = no limit.
    rate: AtomicU64,
    state: Mutex<(f64, Instant)>,
}

impl RateLimiter {
    pub fn new(bytes_per_sec: u64) -> Self {
        RateLimiter { rate: AtomicU64::new(bytes_per_sec), state: Mutex::new((0.0, Instant::now())) }
    }

    /// Change the limit of downloads that are already running. 0 = none.
    pub fn set(&self, bytes_per_sec: u64) {
        self.rate.store(bytes_per_sec, SeqCst);
        *self.state.lock().unwrap() = (0.0, Instant::now());
    }

    pub async fn take(&self, n: usize) {
        let rate = self.rate.load(SeqCst) as f64;
        if rate == 0.0 {
            return;
        }
        let wait = {
            let mut s = self.state.lock().unwrap();
            let now = Instant::now();
            s.0 = (s.0 + rate * now.duration_since(s.1).as_secs_f64()).min(rate / 4.0);
            s.1 = now;
            s.0 -= n as f64;
            if s.0 < 0.0 {
                Duration::from_secs_f64(-s.0 / rate)
            } else {
                Duration::ZERO
            }
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
    }
}

pub fn make_client(ua: &str, pin: Option<(&str, SocketAddr)>) -> Result<Client> {
    let mut b = Client::builder()
        .user_agent(ua)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(STREAM_TIMEOUT)
        .tcp_nodelay(true)
        .tcp_keepalive(Duration::from_secs(30))
        .pool_max_idle_per_host(64);
    if let Some((host, addr)) = pin {
        b = b.resolve(host, addr);
    }
    Ok(b.build()?)
}

#[derive(Debug)]
struct Throttled;
impl std::fmt::Display for Throttled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "server is throttling (429/503)")
    }
}
impl std::error::Error for Throttled {}

/// The server answered, but not with our file (expired link, 403/404, no
/// range support): no point retrying the same server soon.
#[derive(Debug)]
struct Refused(String);
impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Refused {}

/// Where a request goes and the headers allowed there. Always replaced as a
/// whole, so a request never pairs a new URL with another URL's headers.
struct Target {
    url: url::Url,
    headers: reqwest::header::HeaderMap,
}

/// The headers for a request to `url`: the plain ones (Referer rules
/// applied) plus bound credentials when `url` is still the origin.
fn target_for(url: url::Url, origin: &url::Url, kept: bool, plain: &reqwest::header::HeaderMap, creds: &crate::auth::Credentials) -> Arc<Target> {
    let mut headers = crate::auth::plain_for(plain, &url);
    headers.extend(creds.bound_for(origin, &url, kept));
    Arc::new(Target { url, headers })
}

/// One place to get the file from: the server we were sent to (once per
/// server IP), or a mirror.
struct Source {
    client: Client,
    /// Replaced when an expired link is refreshed.
    target: std::sync::RwLock<Arc<Target>>,
    /// Errors in a row.
    fails: AtomicUsize,
    dead: AtomicBool,
    mirror: bool,
}

impl Source {
    fn new(client: Client, target: Arc<Target>, mirror: bool) -> Arc<Source> {
        Arc::new(Source {
            client,
            target: std::sync::RwLock::new(target),
            fails: AtomicUsize::new(0),
            dead: AtomicBool::new(false),
            mirror,
        })
    }
}

struct Shared {
    workers: Mutex<Vec<tokio::task::AbortHandle>>,
    /// Workers wake the controller when they finish or fail, so completion
    /// is acted on at once instead of at the next tick.
    wake: tokio::sync::Notify,
    total: u64,
    validator: String,
    hash: Mutex<Option<String>>,
    sources: std::sync::RwLock<Vec<Arc<Source>>>,
    next_client: AtomicUsize,
    /// A non-mirror source refused us: the link may have expired.
    expired: AtomicBool,
    segs: Mutex<Vec<Seg>>,
    file: File,
    /// Bytes safely written to disk.
    done: AtomicU64,
    /// Bytes received from the network (for a smooth speed reading).
    recv: AtomicU64,
    active: AtomicUsize,
    failed: AtomicUsize,
    throttled: AtomicBool,
    /// Seconds from the server's Retry-After header, if it sent one.
    retry_after: AtomicU64,
    min_piece: u64,
    last_error: Mutex<Option<String>>,
    global: Global,
    /// How many connections the controller wants right now.
    want: AtomicUsize,
    max_chunk: u64,
    debug: bool,
    /// Pausing: every connection stops at once.
    stop: AtomicBool,
}

enum Chunk {
    /// The whole range is finished.
    RangeDone,
    /// This request finished; more of the range is left.
    More,
    /// The server closed the connection early.
    Short,
}

impl Shared {
    /// Claim work: an unclaimed range first, otherwise split the range that
    /// will finish last. A slow connection keeps only a quarter of its rest.
    fn take_work(&self) -> Option<usize> {
        let mut segs = self.segs.lock().unwrap();
        if let Some(i) = segs.iter().position(|s| !s.busy && s.pos < s.end) {
            segs[i].busy = true;
            segs[i].recv = segs[i].pos;
            return Some(i);
        }

        let mut rates: Vec<f64> = segs.iter().filter(|s| s.busy && s.rate > 0.0).map(|s| s.rate).collect();
        rates.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let median = rates.get(rates.len() / 2).copied().unwrap_or(0.0);

        // Only bytes past the in-flight request can be taken, so the victim
        // never has to drop its connection.
        let free_from = |s: &Seg| s.recv.max(s.req_end);
        let eta = |s: &Seg| s.end.saturating_sub(s.recv) as f64 / s.rate.max(1.0);
        let i = segs
            .iter()
            .enumerate()
            // Not worth a new request if the owner finishes soon anyway.
            .filter(|(_, s)| s.busy && s.end.saturating_sub(free_from(s)) >= 2 * self.min_piece && eta(s) > STEAL_MIN_SECS)
            .max_by(|(_, a), (_, b)| eta(a).partial_cmp(&eta(b)).unwrap())?
            .0;

        let s = segs[i];
        let base = free_from(&s);
        let rem = s.end - base;
        let slow = median > 0.0 && s.rate < 0.5 * median;
        let keep = (if slow { rem / 4 } else { rem / 2 }).max(self.min_piece);
        let mid = base + keep;
        segs[i].end = mid;
        let mut new = Seg::new(mid, s.end);
        new.busy = true;
        segs.push(new);
        Some(segs.len() - 1)
    }

    fn release(&self, i: usize) {
        let mut segs = self.segs.lock().unwrap();
        let s = &mut segs[i];
        s.busy = false;
        s.recv = s.pos;
        s.req_end = s.pos;
    }

    /// Called by a worker between requests: leave if there are more
    /// connections than currently wanted. Returns true if this worker left.
    fn should_leave(&self) -> bool {
        loop {
            let a = self.active.load(SeqCst);
            if a <= self.want.load(SeqCst).max(1) {
                return false;
            }
            if self.active.compare_exchange(a, a - 1, SeqCst, SeqCst).is_ok() {
                return true;
            }
        }
    }

    /// The first working source at or after position `ci`.
    fn source(&self, ci: usize) -> Option<Arc<Source>> {
        let s = self.sources.read().unwrap();
        let n = s.len();
        (0..n).map(|k| &s[(ci + k) % n]).find(|x| !x.dead.load(SeqCst)).cloned()
    }

    fn live_sources(&self) -> usize {
        self.sources.read().unwrap().iter().filter(|s| !s.dead.load(SeqCst)).count()
    }

    fn dbg(&self, msg: impl FnOnce() -> String) {
        if self.debug {
            eprintln!("[dbg] {}", msg());
        }
    }

    fn complete(&self) -> bool {
        self.segs.lock().unwrap().iter().all(|s| s.pos >= s.end)
    }

    fn snapshot(&self) -> Vec<Seg> {
        self.segs.lock().unwrap().clone()
    }

    fn update_rates(&self, dt: f64) {
        for s in self.segs.lock().unwrap().iter_mut() {
            let inst = s.recv.saturating_sub(s.last_recv) as f64 / dt;
            s.rate = if s.busy { 0.6 * s.rate + 0.4 * inst } else { 0.0 };
            s.last_recv = s.recv;
        }
    }

    fn set_error(&self, e: &anyhow::Error) {
        *self.last_error.lock().unwrap() = Some(format!("{e:#}"));
    }
}

fn spawn_worker(sh: &Arc<Shared>) -> bool {
    let Ok(permit) = sh.global.conns.clone().try_acquire_owned() else {
        return false;
    };
    match sh.take_work() {
        Some(i) => {
            sh.active.fetch_add(1, SeqCst);
            let task = tokio::spawn(worker(sh.clone(), i, permit));
            let mut workers = sh.workers.lock().unwrap();
            workers.retain(|w| !w.is_finished());
            workers.push(task.abort_handle());
            true
        }
        None => false,
    }
}

async fn worker(sh: Arc<Shared>, mut idx: usize, _permit: OwnedSemaphorePermit) {
    let mut ci = sh.next_client.fetch_add(1, SeqCst);
    let mut fails = 0u32;
    let mut chunk = FIRST_CHUNK.min(sh.max_chunk);
    let mut left = false; // already removed from `active` by should_leave
    loop {
        if sh.stop.load(SeqCst) {
            sh.release(idx);
            break;
        }
        let Some(src) = sh.source(ci) else {
            // Every server failed.
            sh.release(idx);
            sh.failed.fetch_add(1, SeqCst);
            break;
        };
        let t0 = Instant::now();
        match fetch_chunk(&sh, &src, idx, chunk).await {
            Ok((result, bytes)) => {
                src.fails.store(0, SeqCst);
                // Next request lasts ~CHUNK_SECS at this connection's speed.
                let rate = bytes as f64 / t0.elapsed().as_secs_f64().max(0.05);
                chunk = ((rate * CHUNK_SECS) as u64).clamp(MIN_CHUNK.min(sh.max_chunk), sh.max_chunk);
                match result {
                    Chunk::RangeDone => {
                        fails = 0;
                        if sh.should_leave() {
                            left = true;
                            break;
                        }
                        match sh.take_work() {
                            Some(next) => idx = next,
                            None => break,
                        }
                    }
                    Chunk::More => {
                        fails = 0;
                        if sh.should_leave() {
                            sh.dbg(|| "connection closed (fewer wanted)".into());
                            sh.release(idx);
                            left = true;
                            break;
                        }
                    }
                    Chunk::Short => fails += 1,
                }
            }
            Err(e) if is_paused(&e) => {
                sh.release(idx);
                break;
            }
            Err(e) if e.downcast_ref::<Throttled>().is_some() => {
                sh.throttled.store(true, SeqCst);
                sh.release(idx);
                break;
            }
            Err(e) => {
                if e.downcast_ref::<std::io::Error>().is_some() {
                    sh.set_error(&e);
                    sh.failed.fetch_add(1, SeqCst);
                    sh.stop.store(true, SeqCst);
                    sh.release(idx);
                    break;
                }
                fails += 1;
                ci += 1; // try another server next time
                let refused = e.downcast_ref::<Refused>().is_some();
                let n = src.fails.fetch_add(1, SeqCst) + 1;
                // Drop a server that keeps failing, as long as another works.
                if (refused || n >= 4) && sh.live_sources() > 1 {
                    src.dead.store(true, SeqCst);
                    sh.dbg(|| "server dropped".into());
                }
                if refused && !src.mirror {
                    sh.expired.store(true, SeqCst);
                }
                sh.dbg(|| format!("request error (attempt {fails}): {e:#}"));
                sh.set_error(&e);
            }
        }
        if fails > MAX_RETRIES {
            sh.release(idx);
            sh.failed.fetch_add(1, SeqCst);
            break;
        }
        if fails > 0 {
            tokio::time::sleep(Duration::from_millis(300 * (1 << fails.min(5)))).await;
        }
    }
    if !left {
        sh.active.fetch_sub(1, SeqCst);
    }
    sh.wake.notify_one();
}

/// One bounded request for the next part of range `idx`, read to the end so
/// the connection goes back to the pool and the next request reuses it (no
/// new TCP/TLS handshake). Returns the outcome and bytes received.
async fn fetch_chunk(sh: &Shared, src: &Source, idx: usize, chunk: u64) -> Result<(Chunk, u64)> {
    let (from, to) = {
        let mut s = sh.segs.lock().unwrap();
        let seg = &mut s[idx];
        seg.recv = seg.pos;
        let to = seg.end.min(seg.pos.saturating_add(chunk));
        seg.req_end = to;
        (seg.pos, to)
    };
    if from >= to {
        return Ok((Chunk::RangeDone, 0));
    }
    let r = request_range(sh, src, idx, from, to).await;
    let mut s = sh.segs.lock().unwrap();
    let seg = &mut s[idx];
    seg.req_end = seg.pos;
    let got = seg.pos - from;
    r?;
    Ok((
        if seg.pos >= seg.end {
            Chunk::RangeDone
        } else if seg.pos >= to {
            Chunk::More
        } else {
            Chunk::Short
        },
        got,
    ))
}

/// GET bytes [from, to) of the file into range `idx`.
async fn request_range(sh: &Shared, src: &Source, idx: usize, from: u64, to: u64) -> Result<()> {
    let target = src.target.read().unwrap().clone();
    let (mut url, mut headers, mut hops) = (target.url.clone(), target.headers.clone(), 0);
    let resp = loop {
        let request = src
            .client
            .get(url.clone())
            .headers(headers.clone())
            .header("Accept-Encoding", "identity")
            .header(RANGE, format!("bytes={}-{}", from, to - 1));
        let request = if src.mirror { request } else { request.header("If-Range", &sh.validator) };
        let resp = tokio::time::timeout(READ_TIMEOUT, request.send()).await?.map_err(reqwest::Error::without_url)?;
        let next = if resp.status().is_redirection() {
            let to = resp.headers().get(reqwest::header::LOCATION).and_then(|v| v.to_str().ok());
            to.and_then(|to| url.join(to).ok())
        } else if resp.url() == &url {
            break resp;
        } else {
            Some(resp.url().clone())
        };
        // Some sites send only a part of a file to another server. That is
        // fine for the same file. Anything else would be another resource:
        // never use it silently. The refresh path re-checks identity instead.
        let strong = sh.validator.starts_with('"');
        let next = next.filter(|n| !src.mirror && hops < 5 && crate::meta::same_resource(target.url.as_str(), n, strong));
        let Some(next) = next else {
            return Err(Refused("the link now redirects elsewhere".into()).into());
        };
        if !resp.status().is_redirection() {
            break resp;
        }
        if !crate::auth::same_origin(&url, &next) {
            headers = crate::auth::plain_for(&headers, &next);
        }
        (url, hops) = (next, hops + 1);
    };
    let st = resp.status();
    if st == StatusCode::TOO_MANY_REQUESTS || st == StatusCode::SERVICE_UNAVAILABLE {
        if let Some(secs) = resp.headers().get(reqwest::header::RETRY_AFTER).and_then(|v| v.to_str().ok()).and_then(|v| {
            v.trim()
                .parse::<u64>()
                .ok()
                .or_else(|| Some(httpdate::parse_http_date(v).ok()?.duration_since(std::time::SystemTime::now()).ok()?.as_secs()))
        }) {
            sh.retry_after.fetch_max(secs, SeqCst);
        }
        return Err(Throttled.into());
    }
    if st != StatusCode::PARTIAL_CONTENT {
        if !src.mirror && (st.is_success() || st == StatusCode::RANGE_NOT_SATISFIABLE) {
            sh.stop.store(true, SeqCst);
        }
        if st.is_client_error() || st.is_success() {
            return Err(Refused(format!("expected 206 Partial Content, got {st}")).into());
        }
        bail!("expected 206 Partial Content, got {st}");
    }
    let h = resp.headers();
    let validator = if sh.validator.starts_with('"') { "etag" } else { "last-modified" };
    if !identity(h)
        || h.get_all(CONTENT_RANGE).iter().count() != 1
        || h.get(CONTENT_RANGE).and_then(|v| v.to_str().ok()).and_then(exact_range) != Some((from, to - 1, sh.total))
        || resp.content_length().is_some_and(|n| n != to - from)
        || (!src.mirror && h.get(validator).is_none_or(|v| v.as_bytes() != sh.validator.as_bytes()))
    {
        if !src.mirror {
            sh.stop.store(true, SeqCst);
        }
        return Err(Refused("invalid range or changed file".into()).into());
    }

    let mut stream = resp.bytes_stream();
    let mut buf: Vec<u8> = Vec::with_capacity(FLUSH + (256 << 10));
    let mut flushed = Instant::now();
    loop {
        match tokio::time::timeout(READ_TIMEOUT, stream.next()).await {
            Ok(Some(Ok(chunk))) => {
                if sh.stop.load(SeqCst) {
                    return Err(Paused.into());
                }
                sh.recv.fetch_add(chunk.len() as u64, SeqCst);
                if let Some(l) = &sh.global.limiter {
                    l.take(chunk.len()).await;
                }
                // Splits never cut below the request end, so every byte of
                // this response belongs to this range.
                let recv = {
                    let mut s = sh.segs.lock().unwrap();
                    s[idx].recv += chunk.len() as u64;
                    s[idx].recv
                };
                buf.extend_from_slice(&chunk);
                if recv > to {
                    return Err(Refused("excess bytes in range".into()).into());
                }
                // Write out every 1 MiB, or every second on slow links, so a
                // hard stop loses little.
                if (buf.len() >= FLUSH || flushed.elapsed() >= FLUSH_EVERY) && recv < to {
                    flush(sh, idx, &mut buf)?;
                    flushed = Instant::now();
                }
            }
            Ok(None) => {
                flush(sh, idx, &mut buf)?;
                return Ok(());
            }
            Ok(Some(Err(e))) => {
                // Do not commit a final buffer when stream framing failed.
                if sh.segs.lock().unwrap()[idx].recv < to {
                    flush(sh, idx, &mut buf)?;
                }
                return Err(e.without_url().into());
            }
            Err(_) => {
                if sh.segs.lock().unwrap()[idx].recv < to {
                    flush(sh, idx, &mut buf)?;
                }
                bail!("no data for {}s", READ_TIMEOUT.as_secs());
            }
        }
    }
}

/// Write buffered bytes at the range's position, never past its (possibly
/// shortened) end.
fn flush(sh: &Shared, idx: usize, buf: &mut Vec<u8>) -> Result<bool> {
    let (pos, end) = {
        let s = sh.segs.lock().unwrap();
        (s[idx].pos, s[idx].end)
    };
    let n = (buf.len() as u64).min(end.saturating_sub(pos)) as usize;
    if n > 0 {
        tokio::task::block_in_place(|| write_at(&sh.file, &buf[..n], pos)).context("disk write failed")?;
    }
    buf.clear();
    let mut s = sh.segs.lock().unwrap();
    s[idx].pos += n as u64;
    s[idx].recv = s[idx].pos;
    sh.done.fetch_add(n as u64, SeqCst);
    Ok(s[idx].pos >= s[idx].end)
}

#[cfg(windows)]
fn write_at(f: &File, mut data: &[u8], mut off: u64) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !data.is_empty() {
        let n = f.seek_write(data, off)?;
        if n == 0 {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        data = &data[n..];
        off += n as u64;
    }
    Ok(())
}

#[cfg(unix)]
fn write_at(f: &File, data: &[u8], off: u64) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    f.write_all_at(data, off)
}

/// Mark the file sparse so writing near the end doesn't make NTFS zero-fill
/// everything before it first (a real stall on multi-GB files).
#[cfg(windows)]
fn set_sparse(f: &File) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::{Ioctl::FSCTL_SET_SPARSE, IO::DeviceIoControl};
    let mut ret = 0u32;
    unsafe {
        DeviceIoControl(
            f.as_raw_handle() as _,
            FSCTL_SET_SPARSE,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut ret,
            std::ptr::null_mut(),
        );
    }
}

#[cfg(not(windows))]
fn set_sparse(_f: &File) {}

fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// Paths claimed by downloads running in this process, so two parallel
/// downloads of "file.zip" don't pick the same name.
fn reserved() -> &'static Mutex<HashSet<PathBuf>> {
    static R: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

struct Reservation(PathBuf);
impl Drop for Reservation {
    fn drop(&mut self) {
        reserved().lock().unwrap().remove(&reservation_key(&self.0));
    }
}

/// Windows file names ignore case: "File.zip" and "file.zip" are one file.
fn reservation_key(p: &Path) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(p.as_os_str().to_string_lossy().to_lowercase())
    } else {
        p.to_path_buf()
    }
}

/// Lock a partial file against other programs. False: someone else has it.
fn lock(file: &File) -> std::io::Result<bool> {
    match file.try_lock() {
        Ok(()) => Ok(true),
        Err(std::fs::TryLockError::WouldBlock) => Ok(false),
        // Android's shared storage has no locks. The app is one process there,
        // and `reserved` already keeps its downloads apart.
        Err(std::fs::TryLockError::Error(e)) if cfg!(target_os = "android") && e.kind() == std::io::ErrorKind::Unsupported => Ok(true),
        Err(std::fs::TryLockError::Error(e)) => Err(e),
    }
}

// Keep the part locked through verification and publication. Never truncate a
// pre-existing file merely because its name looks like one of our partials.
fn claim(dir: &Path, name: &str, info: &ProbeInfo, owner: Option<&str>) -> Result<(Reservation, File, Option<Meta>)> {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    let mut taken = reserved().lock().unwrap();
    for i in 0.. {
        let path = if i == 0 { dir.join(name) } else { dir.join(format!("{stem} ({i}){ext}")) };
        let part = with_suffix(&path, ".anydl-part");
        let side = with_suffix(&path, ".anydl");
        if taken.contains(&reservation_key(&path)) || path.try_exists()? {
            continue;
        }
        let (file, meta) = if part.try_exists()? {
            if !part.symlink_metadata()?.is_file() || !side.try_exists()? || !side.symlink_metadata()?.is_file() {
                continue;
            }
            let file = OpenOptions::new().read(true).write(true).open(&part)?;
            if !lock(&file)? {
                continue;
            }
            let Some(m) = Meta::load(&side) else { continue };
            // Another download's partial (same link, other job) is not ours.
            if m.owner.is_some() && m.owner.as_deref() != owner {
                continue;
            }
            if !m.matches(info, info.total.unwrap_or(0)) || file.metadata()?.len() != m.total {
                continue;
            }
            (file, Some(m))
        } else {
            if side.try_exists()? {
                continue;
            }
            let file = match OpenOptions::new().read(true).write(true).create_new(true).open(&part) {
                Ok(f) => f,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            };
            if !lock(&file)? {
                continue;
            }
            (file, None)
        };
        taken.insert(reservation_key(&path));
        return Ok((Reservation(path), file, meta));
    }
    unreachable!()
}

#[cfg(windows)]
fn publish(part: &Path, dest: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let (src, dst) = (wide(part), wide(dest));
    // MoveFileW fails if another program created dest while we downloaded.
    if unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileW(src.as_ptr(), dst.as_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}
#[cfg(not(windows))]
fn publish(part: &Path, dest: &Path) -> std::io::Result<()> {
    match std::fs::hard_link(part, dest) {
        Ok(()) => std::fs::remove_file(part),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(e),
        // Shared storage on Android and FAT drives have no hard links.
        Err(_) => rename_new(part, dest),
    }
}

/// Rename without replacing a file that is already there.
#[cfg(any(not(windows), test))]
fn rename_new(part: &Path, dest: &Path) -> std::io::Result<()> {
    if dest.try_exists()? {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    std::fs::rename(part, dest)
}

pub fn style_bar(pb: &ProgressBar, total: Option<u64>) {
    let t = if total.is_some() {
        "{prefix:24!} [{bar:30.cyan/blue}] {bytes}/{total_bytes}  {msg}"
    } else {
        "{prefix:24!} {spinner:.green} {bytes}  {msg}"
    };
    pb.set_style(ProgressStyle::with_template(t).unwrap().progress_chars("=> "));
    if let Some(t) = total {
        pb.set_length(t);
    }
}

fn fmt_eta(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 {
        return "--".into();
    }
    let s = secs as u64;
    if s >= 3600 {
        format!("{}h{:02}m", s / 3600, s / 60 % 60)
    } else {
        format!("{}m{:02}s", s / 60, s % 60)
    }
}

/// Print above the progress bars, or plainly when there's no terminal.
pub fn say(pb: &ProgressBar, msg: String) {
    if pb.is_hidden() {
        println!("{msg}");
    } else {
        pb.println(msg);
    }
}

pub struct Outcome {
    pub path: PathBuf,
    pub bytes: u64,
    pub elapsed: Duration,
    pub peak_conns: usize,
    /// Server IPs plus mirrors used.
    pub ips: usize,
    /// Mirrors that helped.
    pub mirrors: usize,
    /// The file matched the SHA-256 the site published (None = none published).
    pub verified: Option<bool>,
}

struct SegDone {
    bytes: u64,
    peak: usize,
    ips: usize,
    mirrors: usize,
    sha256: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub async fn download(
    client: &Client,
    info: &ProbeInfo,
    dir: &Path,
    name: Option<&str>,
    opts: &Options,
    global: &Global,
    pb: &ProgressBar,
) -> Result<Outcome> {
    download_opened(client, info, None, dir, name, opts, global, pb).await
}

/// Like [`download`], reading the whole-file response [`crate::probe::open`]
/// already got, if any.
#[allow(clippy::too_many_arguments)]
pub async fn download_opened(
    client: &Client,
    info: &ProbeInfo,
    opened: Option<reqwest::Response>,
    dir: &Path,
    name: Option<&str>,
    opts: &Options,
    global: &Global,
    pb: &ProgressBar,
) -> Result<Outcome> {
    std::fs::create_dir_all(dir).with_context(|| format!("can't create {}", dir.display()))?;
    let name = crate::probe::sanitize_filename(name.unwrap_or(&info.filename));
    let mut plain = opts.headers.clone();
    let creds = crate::auth::Credentials::take_from(&mut plain).merge(&opts.credentials);
    let scoped;
    let client = if creds.is_private() {
        // No automatic redirects (credentials are decided per destination)
        // and the scoped cookie store.
        let mut b = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(if info.ranges && info.validator().is_some() { READ_TIMEOUT } else { STREAM_TIMEOUT })
            .tcp_nodelay(true)
            .pool_max_idle_per_host(64);
        if !opts.user_agent.is_empty() {
            b = b.user_agent(&opts.user_agent);
        }
        scoped = crate::auth::with_cookies(b, &creds).build()?;
        &scoped
    } else {
        client
    };
    let (reservation, file, resumed) = claim(dir, &name, info, opts.owner.as_deref())?;
    let final_path = reservation.0.clone();
    if let Some(l) = &opts.live {
        *l.path.lock().unwrap() = Some(final_path.clone());
    }
    let part = with_suffix(&final_path, ".anydl-part");
    let meta_path = with_suffix(&final_path, ".anydl");
    pb.set_prefix(final_path.file_name().unwrap_or_default().to_string_lossy().into_owned());

    let started = Instant::now();
    let auth = Auth { plain: &plain, creds: &creds };
    let result = match (info.ranges, info.total) {
        (true, Some(total)) if total > 0 && info.validator().is_some() => {
            segmented(client, info, total, file.try_clone()?, resumed, &meta_path, opts, &auth, global, pb).await
        }
        _ => tokio::select! {
            value=single_stream(client, info, opened, &file, opts, &auth, global, pb)=>value,
            _=async {
                loop {
                    if opts.live.as_ref().is_some_and(|l|l.cancelled()){break}
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            }=>Err(Paused.into()),
            _=tokio::signal::ctrl_c()=>Err(Paused.into()),
        }
        .map(|b| SegDone { bytes: b, peak: 1, ips: 1, mirrors: 0, sha256: None }),
    };
    let r = match result {
        Ok(r) => r,
        Err(e) => {
            if !meta_path.exists() {
                let _ = std::fs::remove_file(&part);
            }
            return Err(e);
        }
    };

    // The site published a checksum: prove the file (from several servers) is intact.
    let verified = match &r.sha256 {
        Some(want) => {
            if let Some(l) = &opts.live {
                l.set_stage("Checking SHA-256");
            }
            pb.set_message("checking SHA-256...");
            let reader = file.try_clone()?;
            let got = tokio::task::spawn_blocking(move || crate::mirrors::sha256_reader(reader)).await??;
            if &got != want {
                let _ = std::fs::remove_file(&part);
                let _ = std::fs::remove_file(&meta_path);
                bail!("the downloaded file failed its SHA-256 check (a server sent bad data), so it was deleted. Try again.");
            }
            Some(true)
        }
        None => None,
    };

    if opts.live.as_ref().is_some_and(|l| l.cancelled()) {
        if !meta_path.exists() {
            let _ = std::fs::remove_file(&part);
        }
        return Err(Paused.into());
    }
    // Before it gets its real name, so nobody can open it unmarked.
    crate::safety::mark_from_internet(&part, info.origin.as_str());
    publish(&part, &final_path).context("couldn't rename the finished file")?;
    let _ = std::fs::remove_file(&meta_path);
    Ok(Outcome {
        path: final_path,
        bytes: r.bytes,
        elapsed: started.elapsed(),
        peak_conns: r.peak,
        ips: r.ips,
        mirrors: r.mirrors,
        verified,
    })
}

/// One client per server IP (IPv4 preferred), so connections are spread
/// across CDN edges instead of all landing on one.
/// Request headers and credentials of one download.
struct Auth<'a> {
    plain: &'a reqwest::header::HeaderMap,
    creds: &'a crate::auth::Credentials,
}

/// Mirrors never get credentials, and only serve public HTTPS links whose
/// URL names the file on its own (no query that might select content).
fn mirrors_allowed(info: &ProbeInfo, private: bool) -> bool {
    !private && info.origin.scheme() == "https" && info.origin.query().is_none()
}

async fn clients_for(client: &Client, info: &ProbeInfo, opts: &Options, private: bool) -> Vec<Client> {
    let fallback = vec![client.clone()];
    if private || !opts.multi_ip || opts.user_agent.is_empty() {
        return fallback;
    }
    let Some(host) = info.final_url.host_str() else { return fallback };
    if host.parse::<std::net::IpAddr>().is_ok() {
        return fallback;
    }
    let port = info.final_url.port_or_known_default().unwrap_or(443);
    let Ok(addrs) = tokio::net::lookup_host((host, port)).await else { return fallback };
    let mut addrs: Vec<SocketAddr> = addrs.collect();
    if addrs.iter().any(|a| a.is_ipv4()) {
        addrs.retain(|a| a.is_ipv4());
    }
    addrs.dedup();
    if addrs.len() < 2 {
        return fallback;
    }
    let pinned: Vec<Client> =
        addrs.into_iter().take(MAX_IPS).filter_map(|a| make_client(&opts.user_agent, Some((host, a))).ok()).collect();
    if pinned.is_empty() {
        fallback
    } else {
        pinned
    }
}

#[allow(clippy::too_many_arguments)]
async fn segmented(
    client: &Client,
    info: &ProbeInfo,
    total: u64,
    file: File,
    resumed: Option<Meta>,
    meta_path: &Path,
    opts: &Options,
    auth: &Auth<'_>,
    global: &Global,
    pb: &ProgressBar,
) -> Result<SegDone> {
    let min_piece = opts.min_piece.max(64 << 10);
    let private = auth.creds.is_private();
    let clients = clients_for(client, info, opts, private).await;
    let host = info.final_url.host_str().unwrap_or("").to_ascii_lowercase();
    let max = opts.max_conns.max(1);
    // Start from what worked on this server last time.
    let learned = if opts.adaptive { crate::hosts::get(&host) } else { None };
    let start_conns = match learned {
        Some(l) => l.conns.clamp(1, max),
        None => opts.start_conns.clamp(1, max),
    };
    let first = target_for(info.final_url.clone(), &info.origin, info.kept, auth.plain, auth.creds);
    let sources: Vec<Arc<Source>> = clients.into_iter().map(|c| Source::new(c, first.clone(), false)).collect();

    let saved_hash = resumed.as_ref().and_then(|m| m.sha256.clone());
    let (file, segs) = match resumed {
        Some(m) => {
            let segs: Vec<Seg> = m
                .segs
                .into_iter()
                .map(|s| Seg { pos: s.pos, recv: s.pos, last_recv: s.pos, req_end: s.pos, ..Seg::new(s.start, s.end) })
                .collect();
            (file, segs)
        }
        None => {
            set_sparse(&file);
            file.set_len(total)?;
            let n = (start_conns as u64).min((total / (4 * min_piece)).max(1));
            let size = total / n;
            let segs = (0..n)
                .map(|i| {
                    let start = i * size;
                    let end = if i == n - 1 { total } else { start + size };
                    Seg::new(start, end)
                })
                .collect();
            (file, segs)
        }
    };
    let already: u64 = segs.iter().map(|s| s.pos - s.start).sum();
    if already > 0 {
        say(pb, format!("  resuming at {:.1}%", already as f64 * 100.0 / total as f64));
    }

    let sh = Arc::new(Shared {
        workers: Mutex::new(vec![]),
        wake: tokio::sync::Notify::new(),
        total,
        hash: Mutex::new(saved_hash),
        validator: info.validator().context("missing validator")?.to_string(),
        sources: std::sync::RwLock::new(sources),
        next_client: AtomicUsize::new(0),
        expired: AtomicBool::new(false),
        segs: Mutex::new(segs),
        file,
        done: AtomicU64::new(already),
        recv: AtomicU64::new(0),
        active: AtomicUsize::new(0),
        failed: AtomicUsize::new(0),
        throttled: AtomicBool::new(false),
        retry_after: AtomicU64::new(0),
        min_piece,
        last_error: Mutex::new(None),
        global: global.clone(),
        want: AtomicUsize::new(start_conns),
        max_chunk: opts.max_chunk.clamp(MIN_CHUNK, MAX_CHUNK),
        debug: std::env::var_os("ANYDL_DEBUG").is_some(),
        stop: AtomicBool::new(false),
    });
    let save = |sh: &Shared| {
        let segs = sh.snapshot();
        sh.file.sync_data().context("cannot sync downloaded data")?;
        Meta {
            origin: Some(info.origin.to_string()),
            sha256: sh.hash.lock().unwrap().clone(),
            owner: opts.owner.clone(),
            // The URL these bytes came from (refreshes keep the same resource).
            url: info.final_url.to_string(),
            total,
            etag: info.etag.clone(),
            last_modified: info.last_modified.clone(),
            segs,
        }
        .save(meta_path)
    };
    struct StopWorkers<'a>(&'a Shared);
    impl Drop for StopWorkers<'_> {
        fn drop(&mut self) {
            self.0.stop.store(true, SeqCst);
            for worker in self.0.workers.lock().unwrap().drain(..) {
                worker.abort();
            }
        }
    }
    let stop = StopWorkers(&sh);
    save(&sh)?;

    // `target`: how many connections we want (grows while speed improves).
    // `throttle_cap`: how many the server tolerates right now (AIMD: cut on
    // 429/503, then probe back up by one every few calm seconds).
    let mut target = if opts.adaptive { start_conns } else { max };
    let mut throttle_cap = max;
    let mut cooldown_until = Instant::now();
    let mut calm_since = Instant::now();
    for _ in 0..target {
        if !spawn_worker(&sh) {
            break;
        }
    }

    style_bar(pb, Some(total));
    pb.set_position(already);
    let mut tick = tokio::time::interval(Duration::from_millis(500));
    let mut last_bytes = 0u64;
    let mut last_t = Instant::now();
    let mut speed = 0.0f64;
    let mut ticks = 0u64;
    let mut last_save = (Instant::now(), sh.done.load(SeqCst));
    let mut peak = 0usize;
    let debug = sh.debug;

    // Adaptive probing: measure total speed at the current connection count,
    // try 2 more, keep them only if total speed rises by more than 10%;
    // otherwise go back to the best count. Re-check every 30 s, because
    // networks change. On a line that one connection already fills, this
    // settles on few connections instead of wasting effort on many.
    enum Probe {
        Settle { until: Instant, rebase: bool },
        Measure { since: Instant, bytes: u64, rebase: bool },
        Hold { until: Instant },
    }
    let mut best_n = target;
    let mut best_speed = 0.0f64;
    let mut last_progress = Instant::now();
    let mut stall_bytes = 0u64;
    let mut probe = Probe::Settle { until: Instant::now() + Duration::from_secs(2), rebase: false };
    let ctrl_c = tokio::signal::ctrl_c();
    tokio::pin!(ctrl_c);

    // Look for mirrors while the download runs; they join when found. Not
    // for logged-in downloads: cookies must never go to other servers.
    let mut finder = (opts.mirrors && mirrors_allowed(info, private) && total >= crate::mirrors::MIN_SIZE).then(|| {
        let (client, origin, fin) = (client.clone(), info.origin.clone(), info.final_url.clone());
        tokio::spawn(async move { crate::mirrors::find(&client, &origin, &fin, total).await })
    });
    let mut mirrors_used = 0usize;
    let mut sha256 = sh.hash.lock().unwrap().clone();
    let mut last_refresh: Option<Instant> = None;
    let mut refresher: Option<tokio::task::JoinHandle<Option<Arc<Target>>>> = None;

    loop {
        let woke = tokio::select! {
            _ = tick.tick() => false,
            _ = sh.wake.notified() => true,
            _ = &mut ctrl_c => {
                save(&sh)?;
                pb.abandon_with_message("paused");
                bail!("Paused. Run the same command again to resume.");
            }
        };
        if woke {
            // A worker finished or failed. Completion is handled now (mirror
            // discovery can no longer help a finished file); a failure or a
            // stop goes through the normal checks below; anything else waits
            // for the tick.
            if sh.complete() && sh.active.load(SeqCst) == 0 && !sh.stop.load(SeqCst) {
                if let Some(h) = finder.take() {
                    h.abort();
                }
                break;
            }
            let failing = sh.stop.load(SeqCst) || (sh.active.load(SeqCst) == 0 && sh.failed.load(SeqCst) > 0);
            let cancelled = opts.live.as_ref().is_some_and(|l| l.cancelled());
            if !failing && !cancelled {
                continue;
            }
        }
        ticks += 1;
        let now = Instant::now();
        let dt = now.duration_since(last_t).as_secs_f64().max(0.001);
        let done = sh.done.load(SeqCst);
        let recv = sh.recv.load(SeqCst);
        let inst = (recv - last_bytes) as f64 / dt;
        speed = if ticks <= 2 { inst } else { 0.7 * speed + 0.3 * inst };
        last_bytes = recv;
        last_t = now;
        sh.update_rates(dt);

        let active = sh.active.load(SeqCst);
        peak = peak.max(active);
        if let Some(live) = &opts.live {
            // Show buffered bytes immediately. Resume metadata and completion
            // still use only the positions successfully written to disk.
            let segments: Vec<_> = sh.snapshot().iter().map(|s| {
                let shown = if s.busy { s.recv.clamp(s.pos, s.end) } else { s.pos };
                [s.start, s.end, shown]
            }).collect();
            let received = segments.iter().map(|[start, _, pos]| pos - start).sum();
            live.publish(Some(total), received, speed, active);
            *live.segs.lock().unwrap() = segments;
            if live.cancelled() {
                // Stop every connection, wait for them to write what they
                // have, then save progress for a later resume.
                sh.stop.store(true, SeqCst);
                sh.want.store(0, SeqCst);
                let deadline = Instant::now() + Duration::from_secs(5);
                while sh.active.load(SeqCst) > 0 && Instant::now() < deadline {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                save(&sh)?;
                live.speed.store(0, SeqCst);
                live.conns.store(0, SeqCst);
                return Err(Paused.into());
            }
        }
        pb.set_position(done);
        pb.set_message(format!(
            "{}/s  {} conn  ETA {}",
            HumanBytes(speed as u64),
            active,
            fmt_eta((total - done) as f64 / speed)
        ));

        if sh.complete() && sh.active.load(SeqCst) == 0 && finder.is_none() && !sh.stop.load(SeqCst) {
            break;
        }
        // Checkpoint: every second while data arrives, at least every 4 s.
        let since = now.duration_since(last_save.0);
        if (since >= SAVE_EVERY && done != last_save.1) || since >= SAVE_IDLE {
            save(&sh)?;
            last_save = (now, done);
        }

        // Mirrors found: add them and let the controller try more connections.
        if sh.complete() && finder.as_ref().is_some_and(|h| !h.is_finished()) {
            // Avoid delaying small transfers for slow mirror discovery. No
            // mirror has supplied data unless its checksum was checkpointed.
            finder.take().unwrap().abort();
            continue;
        }
        if finder.as_ref().is_some_and(|h| h.is_finished()) {
            if let Some(Ok(found)) =
                finder.take().map(|h| futures_util::FutureExt::now_or_never(h).unwrap_or(Ok(Default::default())))
            {
                let Some(digest) = found.sha256 else { continue };
                if sha256.as_ref().is_some_and(|old| *old != digest) {
                    bail!("published checksum changed");
                }
                sha256 = Some(digest);
                *sh.hash.lock().unwrap() = sha256.clone();
                save(&sh)?;
                mirrors_used = found.urls.len();
                if mirrors_used > 0 {
                    let mut s = sh.sources.write().unwrap();
                    for u in &found.urls {
                        let plain = target_for(u.clone(), u, false, &Default::default(), &Default::default());
                        s.push(Source::new(client.clone(), plain, true));
                    }
                    drop(s);
                    if opts.adaptive {
                        target = (target.max(best_n) + 2 * mirrors_used).min(max);
                        best_speed = 0.0;
                        probe = Probe::Settle { until: now + Duration::from_millis(1500), rebase: true };
                    }
                    say(pb, format!("  + {mirrors_used} mirror{} of this file", if mirrors_used == 1 { "" } else { "s" }));
                    if let Some(l) = &opts.live {
                        l.set_stage(format!("Receiving data from {} servers", mirrors_used + 1));
                    }
                }
            }
        }

        // The link we were sent to stopped working (signed links expire), or
        // sends us elsewhere: ask the original link again for a fresh one.
        if let Some(h) = refresher.take_if(|h| h.is_finished()) {
            if let Some(Ok(Some(fresh))) = futures_util::FutureExt::now_or_never(h) {
                for s in sh.sources.read().unwrap().iter().filter(|s| !s.mirror) {
                    // URL and its headers change together.
                    *s.target.write().unwrap() = fresh.clone();
                    s.fails.store(0, SeqCst);
                    s.dead.store(false, SeqCst);
                }
                say(pb, "  link refreshed".into());
            }
        }
        if sh.expired.swap(false, SeqCst)
            && refresher.is_none()
            && last_refresh.is_none_or(|t| now - t > Duration::from_secs(5))
        {
            last_refresh = Some(now);
            let (client, origin, ua) = (client.clone(), info.origin.to_string(), opts.user_agent.clone());
            let (plain, creds) = (auth.plain.clone(), auth.creds.clone());
            let validator = sh.validator.clone();
            let current = sh.source(0).map(|s| s.target.read().unwrap().url.clone()).unwrap_or_else(|| info.final_url.clone());
            refresher = Some(tokio::spawn(async move {
                // Credentials are decided again for the new destination.
                let p = crate::probe::probe_auth(&client, &origin, &plain, &creds, &ua).await.ok()?;
                // Only the same resource: same validator, size, and URL up to
                // its signature (another host, port or path is another file).
                (p.ranges
                    && p.total == Some(total)
                    && (validator.starts_with('"') || crate::meta::same_video(current.as_str(), &p.final_url))
                    && p.validator() == Some(validator.as_str())
                    && crate::meta::same_resource(current.as_str(), &p.final_url, true))
                .then(|| target_for(p.final_url.clone(), &p.origin, p.kept, &plain, &creds))
            }));
        }
        if debug && ticks % 2 == 0 {
            eprintln!(
                "[dbg t={:.1}s] speed={}/s active={} target={} best={}@{}/s cap={} segs={} ips={}",
                ticks as f64 / 2.0,
                HumanBytes(speed as u64),
                active,
                target,
                best_n,
                HumanBytes(best_speed as u64),
                throttle_cap,
                sh.segs.lock().unwrap().len(),
                sh.live_sources()
            );
        }

        if sh.throttled.swap(false, SeqCst) {
            throttle_cap = active.max(1);
            let requested = sh.retry_after.swap(0, SeqCst);
            if requested > 300 {
                save(&sh)?;
                bail!("server requested a delay of {requested} seconds. Resume after that interval.");
            }
            let wait = requested.max(2);
            cooldown_until = now + Duration::from_secs(wait);
            calm_since = now;
            if debug {
                eprintln!("[dbg] server throttled: cap -> {throttle_cap}, waiting {wait}s");
            }
        } else if throttle_cap < max && now >= cooldown_until && now - calm_since >= Duration::from_secs(5) {
            throttle_cap += 1;
            calm_since = now;
        }

        if recv != stall_bytes {
            stall_bytes = recv;
            last_progress = now;
        }
        let stalled = now >= cooldown_until && now - last_progress > STALL_LIMIT;
        if sh.stop.load(SeqCst) || (active == 0 && sh.failed.load(SeqCst) > 0) || stalled {
            if stalled && sh.last_error.lock().unwrap().is_none() {
                *sh.last_error.lock().unwrap() = Some(format!("no data for {}s", STALL_LIMIT.as_secs()));
            }
            save(&sh)?;
            pb.abandon_with_message("failed");
            let why = sh.last_error.lock().unwrap().clone().unwrap_or_default();
            bail!("download failed: {why}\nProgress is saved; run again to resume.");
        }

        if opts.adaptive {
            let grow_or_hold = |target: &mut usize| {
                if *target < max && *target < throttle_cap {
                    *target = (*target + 4).min(max);
                    Probe::Settle { until: now + Duration::from_millis(1500), rebase: false }
                } else {
                    Probe::Hold { until: now + Duration::from_secs(30) }
                }
            };
            match probe {
                Probe::Settle { until, rebase } if now >= until => {
                    probe = Probe::Measure { since: now, bytes: recv, rebase };
                }
                Probe::Measure { since, bytes, rebase } if now - since >= Duration::from_millis(2500) => {
                    let s = (recv - bytes) as f64 / (now - since).as_secs_f64();
                    let reached = active >= target.min(throttle_cap);
                    if rebase || (reached && s > best_speed * 1.10) {
                        if debug {
                            eprintln!("[dbg] {} conn -> {}/s: keep", target, HumanBytes(s as u64));
                        }
                        best_speed = s;
                        best_n = target;
                        probe = grow_or_hold(&mut target);
                    } else {
                        if debug {
                            eprintln!(
                                "[dbg] {} conn -> {}/s: no real gain over {} conn, going back",
                                target,
                                HumanBytes(s as u64),
                                best_n
                            );
                        }
                        target = best_n;
                        probe = Probe::Hold { until: now + Duration::from_secs(30) };
                    }
                }
                Probe::Hold { until } if now >= until => {
                    probe = Probe::Settle { until: now, rebase: true };
                }
                _ => {}
            }
        }
        let desired = target.min(throttle_cap);
        sh.want.store(desired, SeqCst);

        // Fill up to the allowed count (also replaces throttled/failed workers).
        if now >= cooldown_until {
            let mut a = sh.active.load(SeqCst);
            let mut added = 0;
            while a < desired && added < 4 && spawn_worker(&sh) {
                a += 1;
                added += 1;
            }
        }
    }

    // Close every handle before renaming (Windows won't rename an open file).
    let deadline = Instant::now() + Duration::from_secs(10);
    while Arc::strong_count(&sh) > 1 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    drop(stop);
    sh.file.sync_all().context("cannot sync completed download")?;
    pb.finish_with_message("done");
    let ips = sh.sources.read().unwrap().len();
    drop(sh);
    if let Some(h) = finder {
        h.abort();
    }
    // Remember the best connection count for this server (not when mirrors
    // helped: that number was about all of them together).
    if opts.adaptive && mirrors_used == 0 && best_speed > 0.0 && total - already >= 8 << 20 {
        crate::hosts::put(&host, best_n, best_speed);
    }
    Ok(SegDone { bytes: total - already, peak, ips, mirrors: mirrors_used, sha256 })
}

/// Servers without range support: one connection, no resume.
#[allow(clippy::too_many_arguments)]
async fn single_stream(
    client: &Client,
    info: &ProbeInfo,
    opened: Option<reqwest::Response>,
    file: &File,
    opts: &Options,
    auth: &Auth<'_>,
    global: &Global,
    pb: &ProgressBar,
) -> Result<u64> {
    say(pb, "  no safe range validator: using 1 connection".into());
    let _permit = global.conns.clone().acquire_owned().await?;
    let resp = match opened {
        Some(resp) => resp,
        None => client
            .get(info.final_url.clone())
            .headers(target_for(info.final_url.clone(), &info.origin, info.kept, auth.plain, auth.creds).headers.clone())
            .header("Accept-Encoding", "identity")
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(reqwest::Error::without_url)?,
    };
    if resp.status() != StatusCode::OK || !identity(resp.headers()) {
        bail!("expected a complete, unencoded file");
    }
    if let (Some(a), Some(b)) = (info.total, resp.content_length()) {
        if a != b {
            bail!("file size changed after probing")
        }
    }
    let total = info.total.or(resp.content_length());
    style_bar(pb, total);
    let mut stream = resp.bytes_stream();
    let mut buf: Vec<u8> = Vec::with_capacity(FLUSH + (256 << 10));
    let mut off = 0u64;
    // Shown four times a second, with the speed of the last moments.
    let (mut shown, mut shown_at, mut speed) = (0u64, Instant::now(), 0f64);
    let mut written = Instant::now();
    loop {
        if let Some(l) = &opts.live {
            while l.hold.load(SeqCst) {
                if l.cancelled() { return Err(Paused.into()); }
                tokio::time::sleep(Duration::from_millis(75)).await;
                shown_at = Instant::now();
                speed = 0.0;
            }
        }
        let next = tokio::time::timeout(STREAM_TIMEOUT, stream.next())
            .await
            .map_err(|_| anyhow!("no data for {}s", STREAM_TIMEOUT.as_secs()))?;
        let end = match next {
            Some(chunk) => {
                let chunk = chunk?;
                if opts.live.as_ref().is_some_and(|l| l.cancelled()) {
                    return Err(Paused.into()); // no ranges: starts over next time
                }
                if let Some(l) = &global.limiter {
                    l.take(chunk.len()).await;
                }
                buf.extend_from_slice(&chunk);
                false
            }
            None => true,
        };
        if buf.len() >= FLUSH || (!buf.is_empty() && (end || written.elapsed() >= FLUSH_EVERY)) {
            tokio::task::block_in_place(|| write_at(&file, &buf, off))?;
            off += buf.len() as u64;
            buf.clear();
            written = Instant::now();
        }
        let secs = shown_at.elapsed().as_secs_f64();
        if end || shown == 0 || secs >= 0.25 {
            let done = off + buf.len() as u64;
            if secs > 0.05 {
                let now = (done - shown) as f64 / secs;
                speed = if speed == 0.0 { now } else { speed * 0.75 + now * 0.25 };
            }
            (shown, shown_at) = (done, Instant::now());
            pb.set_position(done);
            if let Some(l) = &opts.live {
                l.publish(total, done, speed, 1);
                // End 0 = not known yet.
                *l.segs.lock().unwrap() = vec![[0, total.unwrap_or(if end { done } else { 0 }), done]];
            }
            pb.set_message(format!("{}/s", HumanBytes(speed as u64)));
        }
        if end {
            break;
        }
    }
    if let Some(t) = total {
        if off != t {
            bail!("connection closed early ({off} of {t} bytes)");
        }
    }
    pb.finish_with_message("done");
    file.sync_all().context("cannot sync completed download")?;
    Ok(off)
}

#[cfg(test)]
mod integrity_tests {
    use super::*;

    #[test]
    fn publish_preserves_late_destination() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("file.bin");
        let part = with_suffix(&dest, ".anydl-part");
        std::fs::write(&part, b"new").unwrap();
        std::fs::write(&dest, b"original").unwrap();
        assert!(publish(&part, &dest).is_err());
        assert_eq!(std::fs::read(dest).unwrap(), b"original");
        assert_eq!(std::fs::read(part).unwrap(), b"new");
    }
}

#[cfg(test)]
mod mirror_tests {
    use super::*;

    #[test]
    fn mirrors_never_serve_private_or_selected_links() {
        let info = |u: &str| crate::probe::ProbeInfo {
            origin: url::Url::parse(u).unwrap(),
            final_url: url::Url::parse(u).unwrap(),
            total: Some(1),
            ranges: true,
            filename: "f".into(),
            content_type: None,
            etag: None,
            last_modified: None,
            date: None,
            kept: true,
            response: String::new(),
        };
        assert!(mirrors_allowed(&info("https://example.org/f.iso"), false));
        assert!(!mirrors_allowed(&info("https://example.org/f.iso"), true), "authenticated download");
        assert!(!mirrors_allowed(&info("http://example.org/f.iso"), false));
        assert!(!mirrors_allowed(&info("https://example.org/get?id=1"), false));
    }

    #[test]
    fn finishing_without_hard_links_never_replaces_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let (part, dest) = (dir.path().join("a.anydl-part"), dir.path().join("a"));
        std::fs::write(&part, "new").unwrap();
        std::fs::write(&dest, "old").unwrap();
        assert_eq!(rename_new(&part, &dest).unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&dest).unwrap(), b"old");
        std::fs::remove_file(&dest).unwrap();
        rename_new(&part, &dest).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"new");
        assert!(!part.exists());
    }
}
