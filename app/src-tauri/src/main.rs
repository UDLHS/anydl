#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! anydl desktop app: a desktop window over the anydl engine.

mod appupdate;
mod assoc;
mod bridge;
mod finished;
mod grab;
mod inspect;
mod jobs;
mod persist;
mod tools;
mod updater;

use jobs::{Job, Kind, Manager, Settings, Status};
use serde::Deserialize;
use std::{path::PathBuf, sync::Arc};
use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Manager as _, State, WindowEvent,
};

type M<'a> = State<'a, Arc<Manager>>;

#[tauri::command]
fn list_downloads(m: M) -> Vec<jobs::JobView> {
    m.list()
}

/// The one version number (from Cargo.toml) the window shows.
#[tauri::command]
fn app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Problems found while loading, handed over once (the window asks when ready).
#[tauri::command]
fn startup_warnings(m: M) -> Vec<String> {
    std::mem::take(&mut *m.warnings.lock().unwrap())
}

#[tauri::command]
fn get_settings(m: M) -> Settings {
    m.settings()
}

#[tauri::command]
fn save_settings(m: M, s: Settings) -> Result<(), String> {
    m.set_settings(s).map_err(|e| e.to_string())
}

#[tauri::command]
fn pairing_code(m: M) -> Result<String, String> {
    bridge::pairing_code(&m.data_dir).map_err(|e| e.to_string())
}
#[tauri::command]
fn browser_inbox(m: M) -> Result<Vec<bridge::LinkEvent>, String> {
    bridge::pending(&m.data_dir).map_err(|e| e.to_string())
}
#[tauri::command]
fn browser_file(url: String, filename: Option<String>, size: Option<u64>) -> Option<inspect::LinkInfo> {
    match filename {
        Some(name) => inspect::from_browser(&url, &name, size),
        None => inspect::direct_hint(&url),
    }
}
#[tauri::command]
fn dismiss_link(m: M, token: u64) -> Result<(), String> {
    m.save().map_err(|e| e.to_string())?;
    bridge::dismiss(&m.data_dir, token).map_err(|e| e.to_string())?;
    m.save().map_err(|e| e.to_string())
}

#[tauri::command]
fn dir_for(m: M, category: String) -> String {
    m.dir_for(&category).display().to_string()
}

#[tauri::command]
fn tools_status(m: M) -> serde_json::Value {
    tools::status(&m)
}

/// Download and install media tools. The window asks the user first.
#[tauri::command]
async fn install_tools(app: tauri::AppHandle, m: M<'_>, ids: Vec<String>) -> Result<(), String> {
    tools::install(&m, &app, ids).await
}

#[tauri::command]
fn cancel_tools() {
    tools::cancel()
}

#[tauri::command]
fn open_tool_page(id: String, license: bool) {
    tools::open_page(&id, license)
}

/// Look at a link before downloading. `token` carries the browser's cookies
/// and Referer; `fallbacks` are media URLs the extension saw on the page,
/// `video` means the user pressed the button on a video, called `title`;
/// `playing` is its own address, when it is a plain file.
#[tauri::command]
async fn inspect_link(
    app: tauri::AppHandle,
    m: M<'_>,
    url: String,
    token: Option<u64>,
    fallbacks: Option<Vec<String>>,
    without_tools: Option<bool>,
    video: Option<bool>,
    playing: Option<String>,
    title: Option<String>,
) -> Result<inspect::LinkInfo, String> {
    let ext = token.and_then(|t| bridge::externals().lock().unwrap().get(&t).cloned()).unwrap_or_default();
    let session = Arc::new(bridge::cookie_session(&m.data_dir, ext.cookies.as_ref()).map_err(|e| e.to_string())?);
    let mut ext = ext;
    ext.cookies = session.as_ref().as_ref().map(|p| p.to_path_buf());
    inspect::ahead(&m, &url, Some(m.settings().default_quality).filter(|q| *q > 0), None, session.clone());
    let skip = without_tools.unwrap_or(false);
    let video = video.unwrap_or(false);
    let sniffed = fallbacks.unwrap_or_default();
    let page = ext.referer.clone().unwrap_or_else(|| url.clone());
    let played = || inspect::played(&m, playing.as_deref(), &sniffed, &page, ext.cookies.as_ref(), ext.user_agent.as_deref(), skip, title.as_deref());
    // A page of an unknown site: ask yt-dlp and look at what it plays together.
    let unknown = video && url == page && !anydl::resolve::is_media_site(&url);
    if unknown {
        let (known, found) = tokio::join!(inspect::known(&m, &url, ext.cookies.as_ref()), played());
        // yt-dlp's own support for a site is better than what we saw; its guess isn't.
        let nothing = matches!(known, Ok(None));
        let (guess, sure) = known.ok().flatten().map_or((None, None), |k| if k.site == "Generic" { (Some(k), None) } else { (None, Some(k)) });
        if let Some(info) = sure.or(found).or(guess) {
            return Ok(info);
        }
        // Nobody presses "Download this video" to save the page around it.
        if nothing {
            return Ok(inspect::no_video(&url));
        }
    }
    let mut info = inspect::inspect(&m, &url, ext.referer.as_deref(), ext.cookies.as_ref(), ext.user_agent.as_deref(), skip).await;
    // Failed like an outdated yt-dlp fails: update it and look again.
    if info.kind == "error"
        && info.error.as_deref().is_some_and(|e| e.contains("yt-dlp may be out of date"))
        && updater::update_after_error(&m, &app).await
    {
        info = inspect::inspect(&m, &url, ext.referer.as_deref(), ext.cookies.as_ref(), ext.user_agent.as_deref(), skip).await;
    }
    // The page itself has no known video: use what the browser was playing.
    if info.kind == "error" || video && inspect::not_a_video(&info) {
        let found = if unknown { None } else { played().await };
        if let Some(found) = found {
            return Ok(found);
        }
        if video && info.page {
            return Ok(inspect::no_video(&url));
        }
    }
    Ok(info)
}

/// The browser said what a video is, so there is nothing to inspect. Its links
/// are still needed: get them while the user chooses the folder.
#[tauri::command]
async fn look_ahead(m: M<'_>, url: String, token: Option<u64>, quality: Option<u32>, audio: Option<String>) -> Result<(), String> {
    let cookies = token.and_then(|t| bridge::externals().lock().unwrap().get(&t).and_then(|e| e.cookies.clone()));
    let session = bridge::cookie_session(&m.data_dir, cookies.as_ref()).map_err(|e| e.to_string())?;
    inspect::ahead(&m, &url, quality, audio, Arc::new(session));
    Ok(())
}

#[derive(Deserialize)]
struct AddReq {
    url: String,
    /// "file", "media", "images"; missing = work it out (batch paste).
    kind: Option<Kind>,
    name: Option<String>,
    dir: Option<String>,
    category: Option<String>,
    quality: Option<u32>,
    audio: Option<String>,
    #[serde(default)]
    start: bool,
    token: Option<u64>,
    site: Option<String>,
    size: Option<u64>,
    #[serde(default)]
    resumable: bool,
    description: Option<String>,
    /// Torrents: picked file indexes and the saved .torrent.
    files: Option<Vec<usize>>,
    source: Option<String>,
    /// A web page to save as it is (.html).
    #[serde(default)]
    page: bool,
}

fn new_job(m: &Manager, r: &AddReq, kind: Kind, name: String, category: String) -> Job {
    let ext = r.token.and_then(|t| bridge::externals().lock().unwrap().get(&t).cloned()).unwrap_or_default();
    let dir = r.dir.as_ref().filter(|d| !d.trim().is_empty()).map(PathBuf::from).unwrap_or_else(|| m.dir_for(&category));
    let q = m.settings().default_quality;
    Job {
        id: 0,
        url: r.url.clone(),
        kind,
        name: anydl::probe::sanitize_filename(&name),
        dir,
        path: None,
        category,
        size: r.size.unwrap_or(0),
        done: 0,
        status: Status::Queued,
        error: None,
        quality: r.quality.or((q > 0 && kind == Kind::Media && r.audio.is_none()).then_some(q)),
        audio: r.audio.clone(),
        site: r.site.clone().unwrap_or_default(),
        description: r.description.clone().unwrap_or_default(),
        referer: ext.referer,
        cookies: ext.cookies,
        user_agent: ext.user_agent,
        added: 0,
        finished: None,
        resumable: r.resumable,
        response: String::new(),
        resume_reason: String::new(),
        browser_token: r.token.filter(|_| ext.download && kind == Kind::File),
        files: r.files.clone(),
        source: r.source.as_ref().map(PathBuf::from),
        owner: None,
        part: None,
        page: r.page && kind == Kind::File,
    }
}

#[tauri::command]
async fn add_download(m: M<'_>, req: AddReq) -> Result<Vec<u64>, String> {
    if let Some(kind) = req.kind {
        let cat = req.category.clone().unwrap_or_else(|| "General".into());
        let name = req.name.clone().unwrap_or_else(|| "download".into());
        let job = new_job(&m, &req, kind, name, cat);
        return Ok(vec![m.add(job, req.start)]);
    }
    // Batch paste: inspect, then add with sensible defaults.
    let info = match inspect::direct_hint(&req.url) {
        Some(info) => info,
        None => inspect::inspect(&m, &req.url, None, None, None, false).await,
    };
    let site = Some(info.site.clone()).filter(|s| !s.is_empty());
    let r = AddReq { site, size: info.size, resumable: info.resumable, ..req };
    let ids = match info.kind.as_str() {
        "file" => {
            vec![m.add(new_job(&m, &AddReq { url: info.url.clone(), page: info.page, ..r }, Kind::File, info.filename, info.category), r.start)]
        }
        "media" => vec![m.add(new_job(&m, &r, Kind::Media, info.filename, info.category), r.start)],
        "playlist" => info
            .entries
            .iter()
            .map(|e| {
                let er = AddReq {
                    url: e.url.clone(),
                    site: r.site.clone(),
                    dir: Some(m.dir_for("Video").join(anydl::probe::sanitize_filename(&info.title)).display().to_string()),
                    ..AddReq::blank()
                };
                m.add(new_job(&m, &er, Kind::Media, format!("{}.mp4", e.title), "Video".into()), r.start)
            })
            .collect(),
        "images" => vec![m.add(new_job(&m, &r, Kind::Images, info.title, "Images".into()), r.start)],
        "torrent" => {
            vec![m.add(
                new_job(&m, &AddReq { source: info.source.clone(), ..r }, Kind::Torrent, info.title, info.category),
                r.start,
            )]
        }
        // A video page, most likely: it waits in the list until the tools are there.
        "tools" => {
            let name = format!("{} (video page)", r.url.split("//").last().unwrap_or("link"));
            let id = m.add(new_job(&m, &r, Kind::Media, name, "Video".into()), false);
            let why = tools::required(m.tools().as_deref(), false).err();
            m.fail(id, why.as_deref().unwrap_or("Open Options → Media tools, install, then press Resume."));
            vec![id]
        }
        _ => {
            let mut j = new_job(&m, &r, Kind::File, r.url.rsplit('/').next().unwrap_or("link").to_string(), "General".into());
            j.status = Status::Error;
            j.error = info.error.or(Some("pick the files on this page with Add URL".into()));
            let id = m.add(j, false);
            m.fail(id, "nothing to download directly; open it with Add URL to choose files");
            vec![id]
        }
    };
    Ok(ids)
}

impl AddReq {
    fn blank() -> AddReq {
        AddReq {
            url: String::new(),
            kind: None,
            name: None,
            dir: None,
            category: None,
            quality: None,
            audio: None,
            start: true,
            token: None,
            site: None,
            size: None,
            resumable: false,
            description: None,
            files: None,
            source: None,
            page: false,
        }
    }
}

#[tauri::command]
fn pause(m: M, ids: Vec<u64>) {
    m.pause(&ids)
}
#[tauri::command]
fn resume(m: M, ids: Vec<u64>) {
    m.resume(&ids)
}
#[tauri::command]
fn stop_all(m: M) {
    m.stop_all()
}
#[tauri::command]
fn start_queue(m: M) {
    m.start_queue()
}
#[tauri::command]
fn stop_queue(m: M) {
    m.stop_queue()
}
#[tauri::command]
fn remove(m: M, ids: Vec<u64>, delete_files: bool) {
    m.remove(&ids, delete_files)
}
#[tauri::command]
fn remove_done(m: M) {
    m.remove_done()
}

fn explorer(args: &[&std::ffi::OsStr]) {
    let _ = std::process::Command::new("explorer.exe").args(args).spawn();
}

#[tauri::command]
fn open_file(m: M, id: u64) {
    if let Some(p) = m.get(id).and_then(|j| j.path) {
        explorer(&[p.as_os_str()]);
    }
}

#[tauri::command]
fn open_folder(m: M, id: u64) {
    let Some(j) = m.get(id) else { return };
    match j.path.filter(|p| p.exists()) {
        Some(p) if p.is_file() => {
            // Keep /select, outside the quotes Windows adds to paths with spaces.
            explorer(&[std::ffi::OsStr::new("/select,"), p.as_os_str()]);
        }
        Some(p) => explorer(&[p.as_os_str()]),
        None => {
            let _ = std::fs::create_dir_all(&j.dir);
            explorer(&[j.dir.as_os_str()]);
        }
    }
}

#[tauri::command]
async fn pick_folder(app: tauri::AppHandle) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_folder(move |f| {
        let _ = tx.send(f.and_then(|p| p.into_path().ok()).map(|p| p.display().to_string()));
    });
    rx.await.ok().flatten()
}

#[tauri::command]
async fn pick_torrent(app: tauri::AppHandle) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().add_filter("Torrent files", &["torrent"]).pick_file(move |f| {
        let _ = tx.send(f.and_then(|p| p.into_path().ok()).map(|p| p.display().to_string()));
    });
    rx.await.ok().flatten()
}

#[tauri::command]
fn read_clipboard() -> String {
    arboard::Clipboard::new().and_then(|mut c| c.get_text()).unwrap_or_default()
}

#[tauri::command]
async fn ytdlp_status(m: M<'_>) -> Result<updater::State, String> {
    let mut s = updater::state(&m);
    if s.version.is_empty() {
        if let Some(t) = m.tools() {
            s.version = t.ytdlp_version().await.unwrap_or_default();
        }
    }
    Ok(s)
}

#[tauri::command]
async fn update_ytdlp(app: tauri::AppHandle, m: M<'_>) -> Result<updater::State, String> {
    if m.media_running() {
        return Err("A video download is running. Try again when it finishes.".into());
    }
    Ok(updater::update(&m, &app).await)
}

#[tauri::command]
fn app_update_status(app: tauri::AppHandle) -> appupdate::View {
    appupdate::view(&app)
}

#[tauri::command]
async fn check_app_update(app: tauri::AppHandle) -> Result<appupdate::View, String> {
    appupdate::check(&app).await;
    Ok(appupdate::view(&app))
}

#[tauri::command]
fn update_notes(app: tauri::AppHandle) {
    appupdate::open_notes(&app)
}

/// True if anydl waits for downloads to finish first.
#[tauri::command]
fn install_app_update(app: tauri::AppHandle, m: M) -> bool {
    appupdate::install_soon(&app, &m)
}

#[tauri::command]
fn grab_start(app: tauri::AppHandle, req: grab::GrabReq) -> Result<(), String> {
    grab::start(app, req)
}

#[tauri::command]
fn grab_stop() {
    grab::stop()
}

#[tauri::command]
fn magnet_handler() -> Option<String> {
    assoc::magnet_default()
}

#[tauri::command]
fn open_default_apps() {
    assoc::open_default_apps()
}

static LINK_TAKEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The magnet link or .torrent file Windows started us with (once).
#[tauri::command]
fn startup_link() -> Option<String> {
    if LINK_TAKEN.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return None;
    }
    assoc::link_in(&std::env::args().collect::<Vec<_>>())
}

#[tauri::command]
fn quit(app: tauri::AppHandle, m: M) {
    m.stop_all();
    std::thread::sleep(std::time::Duration::from_millis(600));
    if let Err(e) = m.save() {
        eprintln!("Queue save failed: {e}");
        return;
    }
    appupdate::on_exit(&app, &m);
    app.exit(0);
}

fn main() {
    tauri::Builder::default()
        // Opening anydl again (or a magnet link while it runs) goes to this window.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            bridge::show_main(app);
            if let Some(url) = assoc::link_in(&args) {
                use tauri::Emitter;
                let _ = app.emit(
                    "external-link",
                    bridge::LinkEvent {
                        sent: None,
                        token: None,
                        url,
                        page_url: None,
                        title: None,
                        filename: None,
                        size: None,
                        video: None,
                        kind: "link".into(),
                        sniffed: vec![],
                    },
                );
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let data_dir = app.path().app_data_dir().unwrap_or_else(|_| PathBuf::from("anydl-data"));
            // Opening a .torrent starts anydl in that file's folder, often Downloads.
            // Programs look for files of theirs in the current folder, so leave it.
            let _ = std::fs::create_dir_all(&data_dir).and_then(|_| std::env::set_current_dir(&data_dir));
            bridge::clean_old_cookies(&data_dir);
            let restarted = appupdate::restarted(&data_dir, &app.package_info().version.to_string());
            if restarted.is_some() {
                LINK_TAKEN.store(true, std::sync::atomic::Ordering::SeqCst);
            }
            let mgr = Manager::new(app.handle().clone(), data_dir)?;
            app.manage(mgr.clone());
            tauri::async_runtime::spawn(mgr.clone().run());
            tauri::async_runtime::spawn(bridge::serve(app.handle().clone(), mgr.clone()));
            tauri::async_runtime::spawn(updater::run(mgr.clone(), app.handle().clone()));
            tauri::async_runtime::spawn(appupdate::run(mgr.clone(), app.handle().clone()));
            bridge::watch_clipboard(app.handle().clone(), mgr.clone());
            let autostart = mgr.settings().start_with_windows;
            std::thread::spawn(move || {
                assoc::register();
                assoc::set_autostart(autostart);
            });
            // Started by Windows at sign-in: stay in the tray.
            if restarted.unwrap_or_else(|| !std::env::args().any(|a| a == "--tray")) {
                bridge::show_main(app.handle());
            }

            // Tray icon: click to show; menu to add from clipboard or quit.
            let show = MenuItem::with_id(app, "show", "Open anydl", true, None::<&str>)?;
            let stop = MenuItem::with_id(app, "stop", "Stop all downloads", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Exit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &stop, &PredefinedMenuItem::separator(app)?, &quit])?;
            let m2 = mgr.clone();
            TrayIconBuilder::with_id("tray")
                .icon(app.default_window_icon().cloned().expect("icon"))
                .tooltip("anydl")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(move |app, e| match e.id.as_ref() {
                    "show" => bridge::show_main(app),
                    "stop" => m2.stop_all(),
                    "quit" => {
                        m2.stop_all();
                        std::thread::sleep(std::time::Duration::from_millis(600));
                        if let Err(e) = m2.save() {
                            eprintln!("Queue save failed: {e}");
                            return;
                        }
                        appupdate::on_exit(app, &m2);
                        app.exit(0)
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, e| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                        bridge::show_main(tray.app_handle());
                    }
                })
                .build(app)?;
            Ok(())
        })
        .on_window_event(|w, e| {
            if w.label() == finished::WINDOW {
                if let WindowEvent::Destroyed = e {
                    finished::closed();
                }
                return;
            }
            if let WindowEvent::CloseRequested { api, .. } = e {
                let to_tray = w.app_handle().state::<Arc<Manager>>().settings().close_to_tray;
                if to_tray || w.app_handle().state::<Arc<Manager>>().save().is_err() {
                    api.prevent_close();
                    let _ = w.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            browser_inbox,
            browser_file,
            dismiss_link,
            pairing_code,
            list_downloads,
            startup_warnings,
            app_version,
            get_settings,
            save_settings,
            dir_for,
            tools_status,
            install_tools,
            cancel_tools,
            open_tool_page,
            inspect_link,
            look_ahead,
            pick_torrent,
            add_download,
            pause,
            resume,
            stop_all,
            start_queue,
            stop_queue,
            remove,
            remove_done,
            open_file,
            open_folder,
            pick_folder,
            read_clipboard,
            startup_link,
            finished::finished_downloads,
            finished::show_finished,
            finished::finished_done,
            magnet_handler,
            ytdlp_status,
            grab_start,
            grab_stop,
            update_ytdlp,
            app_update_status,
            check_app_update,
            install_app_update,
            update_notes,
            open_default_apps,
            quit
        ])
        .run(tauri::generate_context!())
        .expect("error while running anydl");
}
