//! The small "Download complete" window. It is a window of its own, so it is
//! seen while anydl's own window is closed.

use crate::jobs::Manager;
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::{AppHandle, Emitter, Manager as _, State, WebviewUrl, WebviewWindowBuilder};

pub const WINDOW: &str = "finished";

/// What finished since the window opened, and whether it is open or about to be.
static LIST: Mutex<(Vec<u64>, bool)> = Mutex::new((vec![], false));

fn list() -> MutexGuard<'static, (Vec<u64>, bool)> {
    LIST.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn open() -> bool {
    list().1
}

pub fn closed() {
    *list() = (vec![], false);
}

pub fn add(app: &AppHandle, id: u64) {
    let mut l = list();
    l.0.retain(|x| *x != id);
    l.0.push(id);
    if std::mem::replace(&mut l.1, true) {
        drop(l);
        let _ = app.emit_to(WINDOW, "finished-changed", ());
        return;
    }
    drop(l);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // Not over a film, a game or a presentation.
        while full_screen() {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        }
        let window = WebviewWindowBuilder::new(&app, WINDOW, WebviewUrl::App("finished.html".into()))
            .title("Download complete")
            .inner_size(500.0, 246.0)
            .resizable(false)
            .maximizable(false)
            .center()
            .always_on_top(true)
            // The user may be typing somewhere else.
            .focused(false)
            .build();
        if window.is_err() {
            closed();
        }
    });
}

fn full_screen() -> bool {
    use windows_sys::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN};
    let mut state = 0;
    // SAFETY: it only writes the state to the address given.
    let ok = unsafe { SHQueryUserNotificationState(&mut state) } == 0;
    ok && matches!(state, QUNS_BUSY | QUNS_PRESENTATION_MODE | QUNS_RUNNING_D3D_FULL_SCREEN)
}

/// Newest first, without those removed from the list meanwhile.
#[tauri::command]
pub fn finished_downloads(m: State<Arc<Manager>>) -> serde_json::Value {
    let ids = list().0.clone();
    let jobs: Vec<_> = ids.iter().rev().filter_map(|id| m.get(*id)).filter(|j| j.path.is_some()).collect();
    serde_json::json!({ "jobs": jobs, "dark": m.settings().dark })
}

/// The tick in the window: show it for later downloads or not.
#[tauri::command]
pub fn show_finished(app: AppHandle, m: State<Arc<Manager>>, on: bool) -> Result<(), String> {
    let mut s = m.settings();
    s.show_finished = on;
    m.set_settings(s).map_err(|e| e.to_string())?;
    let _ = app.emit("settings-changed", ());
    Ok(())
}

/// Closes the window. `list`: and shows the whole list of downloads.
#[tauri::command]
pub fn finished_done(app: AppHandle, list: bool) {
    if let Some(w) = app.get_webview_window(WINDOW) {
        let _ = w.destroy();
    }
    if list {
        crate::bridge::show_main(&app);
    }
}
