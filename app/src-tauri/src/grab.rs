//! Site Grabber window: runs the engine's crawler in the background and
//! reports progress, then the files it found.

use crate::inspect::{category_for, name_from_url};
use anydl::grab::{GrabOpts, Progress};
use serde::{Deserialize, Serialize};
use std::sync::{atomic::Ordering::SeqCst, Arc, Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter};

#[derive(Deserialize)]
pub struct GrabReq {
    pub start: String,
    pub depth: u32,
    pub same_site: bool,
    pub same_folder: bool,
    pub exts: Vec<String>,
    pub max_pages: usize,
}

#[derive(Serialize, Clone)]
struct Found {
    url: String,
    name: String,
    ext: String,
    category: String,
    page: String,
}

#[derive(Serialize, Clone)]
struct Tick {
    pages: usize,
    waiting: usize,
    files: usize,
    current: String,
}

fn running() -> &'static Mutex<Option<Arc<Progress>>> {
    static R: OnceLock<Mutex<Option<Arc<Progress>>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

fn tick(p: &Progress) -> Tick {
    Tick {
        pages: p.pages.load(SeqCst),
        waiting: p.waiting.load(SeqCst),
        files: p.files.load(SeqCst),
        current: p.current.lock().unwrap().clone(),
    }
}

pub fn start(app: AppHandle, r: GrabReq) -> Result<(), String> {
    let exts: Vec<String> = r.exts.iter().map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase()).filter(|e| !e.is_empty()).collect();
    if exts.is_empty() {
        return Err("Pick at least one file type.".into());
    }
    let p = Arc::new(Progress::default());
    {
        let mut slot = running().lock().unwrap();
        if let Some(old) = slot.take() {
            old.stop.store(true, SeqCst);
        }
        *slot = Some(p.clone());
    }
    let o = GrabOpts { start: r.start, depth: r.depth.min(10), same_site: r.same_site, same_folder: r.same_folder, exts, max_pages: r.max_pages.clamp(1, 5000) };
    tauri::async_runtime::spawn(async move {
        // Progress twice a second while it runs.
        let (a2, p2) = (app.clone(), p.clone());
        let ticker = tauri::async_runtime::spawn(async move {
            loop {
                let _ = a2.emit("grab-progress", tick(&p2));
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        });
        let result = match anydl::engine::make_client(crate::jobs::CHROME_UA, None) {
            Ok(c) => anydl::grab::grab(&c, &o, &p).await,
            Err(e) => Err(e),
        };
        ticker.abort();
        let stopped = p.stop.load(SeqCst);
        let mut is_current = false;
        {
            let mut slot = running().lock().unwrap();
            if slot.as_ref().is_some_and(|x| Arc::ptr_eq(x, &p)) {
                *slot = None;
                is_current = true;
            }
        }
        if !is_current {
            return; // replaced by a newer grab
        }
        let payload = match result {
            Ok(files) => serde_json::json!({
                "stopped": stopped,
                "pages": p.pages.load(SeqCst),
                "files": files.into_iter().map(|f| {
                    let name = name_from_url(&f.url);
                    Found { category: category_for(&name).into(), name, ext: f.ext, url: f.url, page: f.page }
                }).collect::<Vec<_>>(),
            }),
            Err(e) => serde_json::json!({ "error": format!("{e:#}") }),
        };
        let _ = app.emit("grab-done", payload);
    });
    Ok(())
}

/// Stop reading pages; the files found so far are still shown.
pub fn busy() -> bool {
    running().lock().unwrap().is_some()
}

pub fn stop() {
    if let Some(p) = running().lock().unwrap().as_ref() {
        p.stop.store(true, SeqCst);
    }
}
