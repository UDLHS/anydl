//! Keeps yt-dlp current. Video sites change often and an old yt-dlp stops
//! working, so anydl lets it update itself once a day, and straight away
//! when a site fails in the way an outdated yt-dlp fails.

use crate::jobs::{now, Manager};
use serde::{Deserialize, Serialize};
use std::{sync::Arc, time::Duration};
use tauri::{AppHandle, Emitter};

const DAY: u64 = 24 * 3600;
/// After a site error, update at most this often.
const RETRY_GAP: u64 = 3 * 3600;

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct State {
    /// Last time we asked for a newer yt-dlp (unix seconds).
    pub checked: u64,
    pub version: String,
    /// When a newer version was installed.
    pub updated: Option<u64>,
    pub error: Option<String>,
}

fn file(m: &Manager) -> std::path::PathBuf {
    m.data_dir.join("ytdlp-update.json")
}

pub fn state(m: &Manager) -> State {
    std::fs::read(file(m)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save(m: &Manager, s: &State) {
    if let Err(e)=crate::bridge::atomic(&file(m),&serde_json::to_vec_pretty(s).expect("serializable update state")) {
        eprintln!("Could not save update state: {e}");
    }
}

/// One update at a time.
fn lock() -> &'static tokio::sync::Mutex<()> {
    static L: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    L.get_or_init(Default::default)
}

/// Run yt-dlp's updater now. Returns the state afterwards.
pub async fn update(m: &Manager, app: &AppHandle) -> State {
    let _g = lock().lock().await;
    let mut s = state(m);
    let Some(tools) = m.tools().filter(|t| t.has("yt-dlp")) else {
        s.error = Some("yt-dlp isn't installed".into());
        return s;
    };
    if !tools.can_update_ytdlp() {
        s.error = Some("this is your own copy of yt-dlp, so anydl doesn't update it".into());
        return s;
    }
    s.checked = now();
    match tools.update_ytdlp().await {
        Ok((changed, version)) => {
            s.version = version;
            s.error = None;
            if changed {
                s.updated = Some(now());
                let _ = app.emit("ytdlp-updated", s.version.clone());
            }
        }
        Err(e) => s.error = Some(format!("{e:#}")),
    }
    save(m, &s);
    s
}

/// A site just failed like an outdated yt-dlp fails: update, unless we did
/// recently. True if a newer yt-dlp is now installed (worth trying again).
pub async fn update_after_error(m: &Manager, app: &AppHandle) -> bool {
    if now().saturating_sub(state(m).checked) < RETRY_GAP {
        return false;
    }
    let before = state(m).updated;
    let after = update(m, app).await;
    after.error.is_none() && after.updated != before
}

/// The daily check. Waits while video downloads run, so yt-dlp is never
/// replaced under one.
pub async fn run(m: Arc<Manager>, app: AppHandle) {
    tokio::time::sleep(Duration::from_secs(60)).await;
    // Know the version even before the first update.
    if state(&m).version.is_empty() {
        if let Some(v) = match m.tools() {
            Some(t) => t.ytdlp_version().await,
            None => None,
        } {
            let mut s = state(&m);
            s.version = v;
            save(&m, &s);
        }
    }
    loop {
        if now().saturating_sub(state(&m).checked) >= DAY && !m.media_running() && m.tools().is_some_and(|t| t.can_update_ytdlp()) {
            update(&m, &app).await;
        }
        tokio::time::sleep(Duration::from_secs(3600)).await;
    }
}
