//! Speed v3: remembering what worked for each server.
//!
//! The adaptive controller spends the first 10-20 seconds of a download
//! finding how many connections a server likes. We save the answer per host
//! (%LOCALAPPDATA%\anydl\hosts.json) and start the next download from there.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Learned {
    /// Connection count that gave the best speed.
    pub conns: usize,
    /// That speed, bytes/s.
    pub speed: f64,
    /// Unix time it was saved.
    pub at: u64,
}

/// Forget answers older than this: servers and networks change.
const MAX_AGE: u64 = 30 * 24 * 3600;

fn path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(base).join("anydl").join("hosts.json"))
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// Several downloads finishing at once must not lose each other's writes.
static LOCK: Mutex<()> = Mutex::new(());

fn load_all() -> HashMap<String, Learned> {
    path()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn get(host: &str) -> Option<Learned> {
    let _g = LOCK.lock().unwrap();
    load_all().get(host).copied().filter(|l| now().saturating_sub(l.at) < MAX_AGE && l.conns > 0)
}

pub fn put(host: &str, conns: usize, speed: f64) {
    let Some(p) = path() else { return };
    let _g = LOCK.lock().unwrap();
    let mut all = load_all();
    all.retain(|_, l| now().saturating_sub(l.at) < MAX_AGE);
    all.insert(host.to_ascii_lowercase(), Learned { conns, speed, at: now() });
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = p.with_extension("json.tmp");
    if std::fs::write(&tmp, serde_json::to_vec_pretty(&all).unwrap_or_default()).is_ok() {
        let _ = std::fs::rename(tmp, p);
    }
}
