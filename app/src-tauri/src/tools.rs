//! Media tools (yt-dlp, FFmpeg, Deno, gallery-dl): what is installed, and
//! installing the missing ones after the user agrees.

use crate::jobs::Manager;
use anydl::{engine, media::Tools, toolkit};
use std::sync::{atomic::Ordering::SeqCst, Arc, Mutex};
use tauri::{AppHandle, Emitter};

/// The running install, if any: cancel flag and live numbers.
fn running() -> &'static Mutex<Option<Arc<engine::Live>>> {
    static R: std::sync::OnceLock<Mutex<Option<Arc<engine::Live>>>> = std::sync::OnceLock::new();
    R.get_or_init(Default::default)
}

pub fn status(m: &Manager) -> serde_json::Value {
    let found = m.tools();
    let tools: Vec<_> = toolkit::TOOLS
        .iter()
        .map(|t| {
            let mut v = serde_json::to_value(t).expect("serializable tool");
            v["installed"] = found.as_ref().is_some_and(|f| f.has(t.id)).into();
            v
        })
        .collect();
    serde_json::json!({
        "tools": tools,
        "dir": toolkit::managed_dir().map(|d| d.display().to_string()),
        "installing": running().lock().unwrap().is_some(),
    })
}

/// What a job of this kind can't run without (Deno only matters to some sites).
pub fn required(found: Option<&Tools>, images: bool) -> Result<(), String> {
    let ids: &[&'static str] = if images { &["gallery-dl"] } else { &["yt-dlp", "ffmpeg"] };
    let missing = Tools::missing(found, ids);
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!("{} not installed. Open Options → Media tools, install, then press Resume.", missing.join(" and ")))
}

/// Install the missing ones among `ids`, one after the other.
pub async fn install(m: &Manager, app: &AppHandle, ids: Vec<String>) -> Result<(), String> {
    let live = Arc::new(engine::Live::default());
    {
        let mut r = running().lock().unwrap();
        if r.is_some() {
            return Err("The tools are already being installed.".into());
        }
        *r = Some(live.clone());
    }
    let result = run(m, app, &ids, &live).await;
    *running().lock().unwrap() = None;
    m.reload_tools();
    let _ = app.emit("tools-changed", ());
    result.map_err(|e| if engine::is_paused(&e) { "stopped".into() } else { format!("{e:#}") })
}

async fn run(m: &Manager, app: &AppHandle, ids: &[String], live: &Arc<engine::Live>) -> anyhow::Result<()> {
    let dir = toolkit::managed_dir().ok_or_else(|| anyhow::anyhow!("no folder to install the tools into"))?;
    let found = m.tools();
    let todo: Vec<_> = toolkit::TOOLS
        .iter()
        .filter(|t| ids.iter().any(|i| i == t.id) && !found.as_ref().is_some_and(|f| f.has(t.id)))
        .collect();
    let pb = indicatif::ProgressBar::hidden();
    let global = m.global();
    let opts = toolkit::options(Some(live.clone()));
    for (i, t) in todo.iter().enumerate() {
        if live.cancelled() {
            return Err(engine::Paused.into());
        }
        live.done.store(0, SeqCst);
        live.speed.store(0, SeqCst);
        let work = toolkit::install(t, &dir, &opts, &global, &pb);
        tokio::pin!(work);
        loop {
            let _ = app.emit(
                "tools-progress",
                serde_json::json!({
                    "name": t.name, "index": i + 1, "count": todo.len(), "size": t.size,
                    "done": live.done.load(SeqCst), "speed": live.speed.load(SeqCst),
                    "stage": live.stage.lock().unwrap().clone(),
                }),
            );
            tokio::select! {
                r = &mut work => { r?; break }
                _ = tokio::time::sleep(std::time::Duration::from_millis(400)) => {}
            }
        }
        // Usable straight away, even if a later one fails.
        m.reload_tools();
    }
    Ok(())
}

pub fn busy() -> bool {
    running().lock().unwrap().is_some()
}

pub fn cancel() {
    if let Some(l) = &*running().lock().unwrap() {
        l.cancel.store(true, SeqCst);
    }
}

/// Opens a tool's license or project page. Only addresses from our own list.
pub fn open_page(id: &str, license: bool) {
    if let Some(t) = toolkit::spec(id) {
        let _ = std::process::Command::new("explorer.exe").arg(if license { t.license_url } else { t.home }).spawn();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn jobs_without_their_tools_say_what_to_do() {
        let e = super::required(None, false).unwrap_err();
        assert!(e.contains("yt-dlp and ffmpeg") && e.contains("Options"), "{e}");
        assert!(super::required(None, true).unwrap_err().starts_with("gallery-dl not installed"));
    }
}
