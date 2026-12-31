//! Keeps anydl itself current. A new version is downloaded in the background
//! and put in place when nobody would notice: while the window is closed and
//! nothing downloads, or when the user exits. Only files signed with the
//! project's key are ever run (see `plugins.updater` in tauri.conf.json).

use crate::{assoc, bridge, grab, jobs::{now, Manager}, tools};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::{Arc, Mutex}, time::Duration};
use tauri::{AppHandle, Emitter, Manager as _};
use tauri_plugin_updater::{Update, UpdaterExt};

const DAY: u64 = 24 * 3600;

#[derive(Default)]
struct State {
    /// Downloaded and verified.
    ready: Option<(Update, Vec<u8>)>,
    /// The user pressed the button: don't wait for the window to be closed.
    wanted: bool,
    checked: u64,
    error: Option<String>,
    updated: bool,
}

fn state() -> std::sync::MutexGuard<'static, State> {
    static S: std::sync::OnceLock<Mutex<State>> = std::sync::OnceLock::new();
    S.get_or_init(Default::default).lock().unwrap()
}

/// What the window shows.
#[derive(Serialize)]
pub struct View {
    current: String,
    ready: Option<String>,
    /// The user wants it, and it waits for downloads.
    waiting: bool,
    checked: bool,
    error: Option<String>,
    /// This start is the first one of a new version.
    updated: bool,
}

pub fn view(app: &AppHandle) -> View {
    let s = state();
    View {
        current: app.package_info().version.to_string(),
        ready: s.ready.as_ref().map(|(u, _)| u.version.clone()),
        waiting: s.wanted && s.ready.is_some(),
        checked: s.checked > 0,
        error: s.error.clone(),
        updated: s.updated,
    }
}

/// Kept over the restart.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Attempt {
    version: String,
    at: u64,
    /// The window was open, so open it again.
    window: bool,
    /// The restart has been handled.
    back: bool,
}

const FILE: &str = "app-update.json";

fn attempt(dir: &Path) -> Attempt {
    std::fs::read(dir.join(FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn keep(dir: &Path, a: &Attempt) -> anyhow::Result<()> {
    bridge::atomic(&dir.join(FILE), &serde_json::to_vec(a)?)
}

/// If an update has just restarted anydl: should the window open? The command
/// line is the old one then, so a link in it was already dealt with.
pub fn restarted(dir: &Path, version: &str) -> Option<bool> {
    let mut a = attempt(dir);
    if a.back || now().saturating_sub(a.at) > 600 {
        return None;
    }
    a.back = true;
    let _ = keep(dir, &a);
    state().updated = a.version == version;
    Some(a.window)
}

/// A version that didn't install may be tried again by itself after a day.
fn may_try(a: &Attempt, version: &str, now: u64) -> bool {
    a.version != version || now.saturating_sub(a.at) > DAY
}

/// Look for a newer version and download it. One at a time.
pub async fn check(app: &AppHandle) {
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = ONE.lock().await;
    if state().ready.is_some() {
        return;
    }
    let found = if assoc::is_dev_build() { Err("this copy was built from the source code".to_string()) } else { fetch(app).await };
    let version = {
        let mut s = state();
        match found {
            Ok(found) => {
                s.checked = now();
                s.error = None;
                s.ready = found;
            }
            Err(e) => s.error = Some(e),
        }
        s.ready.as_ref().map(|(u, _)| u.version.clone())
    };
    if let Some(version) = version {
        let _ = app.emit("app-update-ready", version);
    }
}

async fn fetch(app: &AppHandle) -> Result<Option<(Update, Vec<u8>)>, String> {
    let offline = "couldn't reach GitHub. Check your internet and try again";
    let updater = app.updater().map_err(|e| e.to_string())?;
    let look = tokio::time::timeout(Duration::from_secs(30), updater.check());
    let Some(update) = look.await.map_err(|_| offline)?.map_err(|_| offline)? else { return Ok(None) };
    let get = tokio::time::timeout(Duration::from_secs(1800), update.download(|_, _| {}, || {}));
    let bytes = get.await.map_err(|_| offline)?.map_err(|e| format!("the update couldn't be downloaded: {e}"))?;
    Ok(Some((update, bytes)))
}

fn idle(m: &Manager) -> bool {
    !m.busy() && !grab::busy() && !tools::busy()
}

fn window_open(app: &AppHandle) -> bool {
    app.get_webview_window("main").is_some_and(|w| w.is_visible().unwrap_or(true))
}

/// Runs the installer. anydl ends here unless something went wrong.
fn install(app: &AppHandle, m: &Manager, restart: bool) {
    let Some((update, bytes)) = state().ready.take() else { return };
    let a = Attempt { version: update.version.clone(), at: now(), window: window_open(app), back: !restart };
    let result = m
        .save()
        .and_then(|_| keep(&m.data_dir, &a))
        .and_then(|_| Ok(update.restart_after_install(restart).install(bytes)?));
    if let Err(e) = result {
        let mut s = state();
        s.wanted = false;
        s.error = Some(format!("the update couldn't be installed: {e}"));
    }
}

/// The user's button. True if it has to wait for downloads.
pub fn install_soon(app: &AppHandle, m: &Manager) -> bool {
    state().wanted = true;
    if idle(m) {
        install(app, m, true);
        return false;
    }
    true
}

/// What is new in the version that is ready, or else in this one.
pub fn open_notes(app: &AppHandle) {
    let v = view(app);
    let page = format!("https://github.com/UDLHS/anydl/releases/tag/v{}", v.ready.unwrap_or(v.current));
    let _ = std::process::Command::new("explorer.exe").arg(page).spawn();
}

/// anydl is closing for good, a good moment to replace it.
pub fn on_exit(app: &AppHandle, m: &Manager) {
    if m.settings().auto_update {
        install(app, m, false);
    }
}

pub async fn run(m: Arc<Manager>, app: AppHandle) {
    if assoc::is_dev_build() {
        return;
    }
    tokio::time::sleep(Duration::from_secs(45)).await;
    let mut asked = 0;
    loop {
        // After a failure, such as no internet, ask again in an hour.
        let every = if state().error.is_some() { 3600 } else { DAY };
        if m.settings().auto_update && now().saturating_sub(asked) >= every {
            asked = now();
            check(&app).await;
        }
        let ready = state().ready.as_ref().map(|(u, _)| u.version.clone());
        if let Some(version) = ready {
            let quietly = m.settings().auto_update && !window_open(&app) && !crate::finished::open() && may_try(&attempt(&m.data_dir), &version, now());
            if (state().wanted || quietly) && idle(&m) {
                install(&app, &m, true);
            }
        }
        tokio::time::sleep(Duration::from_secs(20)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restart_is_handled_once_and_a_failed_update_waits() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(restarted(dir.path(), "2.0.0"), None);
        keep(dir.path(), &Attempt { version: "2.0.0".into(), at: now(), window: true, back: false }).unwrap();
        assert_eq!(restarted(dir.path(), "1.0.0"), Some(true));
        assert!(!state().updated);
        assert_eq!(restarted(dir.path(), "1.0.0"), None);

        let a = attempt(dir.path());
        assert!(!may_try(&a, "2.0.0", now()));
        assert!(may_try(&a, "2.0.1", now()));
        assert!(may_try(&a, "2.0.0", now() + DAY + 1));

        // Much later, such as after a crash of the installer: an ordinary start.
        keep(dir.path(), &Attempt { version: "2.0.0".into(), at: now() - 3600, window: false, back: false }).unwrap();
        assert_eq!(restarted(dir.path(), "2.0.0"), None);
    }
}
