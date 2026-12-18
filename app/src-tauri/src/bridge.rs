//! The link from the browser extension, and the clipboard watcher.
//!
//! The extension posts to http://127.0.0.1:47321. Only requests from a
//! browser extension (Origin chrome-extension:// or moz-extension://) or from
//! local programs (no Origin) are accepted, so web pages can't add downloads.

use crate::jobs::Manager;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager as _};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

pub const PORT: u16 = 47321;

/// Referer and cookies that came with a link from the browser.
#[derive(Clone, Debug, Default)]
pub struct External {
    pub referer: Option<String>,
    pub cookies: Option<PathBuf>,
}

pub fn externals() -> &'static Mutex<HashMap<u64, External>> {
    static E: OnceLock<Mutex<HashMap<u64, External>>> = OnceLock::new();
    E.get_or_init(Default::default)
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
struct BrowserCookie {
    domain: String,
    name: String,
    value: String,
    #[serde(default = "slash")]
    path: String,
    #[serde(default)]
    secure: bool,
    #[serde(default)]
    http_only: bool,
    #[serde(default)]
    host_only: bool,
    expiration_date: Option<f64>,
}
fn slash() -> String {
    "/".into()
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
struct Incoming {
    url: String,
    page_url: Option<String>,
    referer: Option<String>,
    title: Option<String>,
    filename: Option<String>,
    /// "video" (corner button), "link" (right-click menu), "download" (taken over).
    kind: Option<String>,
    #[serde(default)]
    cookies: Vec<BrowserCookie>,
    /// Media requests the extension saw on the page (m3u8, mp4...).
    #[serde(default)]
    sniffed: Vec<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct LinkEvent {
    pub token: Option<u64>,
    pub url: String,
    pub page_url: Option<String>,
    pub title: Option<String>,
    pub filename: Option<String>,
    pub kind: String,
    pub sniffed: Vec<String>,
}

fn write_cookies(dir: &std::path::Path, token: u64, cookies: &[BrowserCookie]) -> Option<PathBuf> {
    if cookies.is_empty() {
        return None;
    }
    let dir = dir.join("cookies");
    std::fs::create_dir_all(&dir).ok()?;
    let mut s = String::from("# Netscape HTTP Cookie File\n# Written by anydl from your browser\n\n");
    for c in cookies {
        let domain = if c.host_only { c.domain.trim_start_matches('.').to_string() } else if c.domain.starts_with('.') { c.domain.clone() } else { format!(".{}", c.domain) };
        let prefix = if c.http_only { "#HttpOnly_" } else { "" };
        s.push_str(&format!(
            "{prefix}{domain}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            if c.host_only { "FALSE" } else { "TRUE" },
            c.path,
            if c.secure { "TRUE" } else { "FALSE" },
            c.expiration_date.map(|e| e as u64).unwrap_or(0),
            c.name,
            c.value.replace(['\n', '\t'], "")
        ));
    }
    let p = dir.join(format!("{token}.txt"));
    std::fs::write(&p, s).ok()?;
    Some(p)
}

/// Remove cookie files from links that were never downloaded (> 7 days old).
pub fn clean_old_cookies(dir: &std::path::Path) {
    let Ok(rd) = std::fs::read_dir(dir.join("cookies")) else { return };
    for e in rd.flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d > Duration::from_secs(7 * 86400));
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

pub async fn serve(app: AppHandle, mgr: Arc<Manager>) {
    let listener = match TcpListener::bind(("127.0.0.1", PORT)).await {
        Ok(l) => l,
        Err(_) => return, // another copy is running; it owns the port
    };
    loop {
        let Ok((sock, _)) = listener.accept().await else { continue };
        let (app, mgr) = (app.clone(), mgr.clone());
        tokio::spawn(async move {
            let _ = tokio::time::timeout(Duration::from_secs(15), handle(sock, app, mgr)).await;
        });
    }
}

async fn handle(mut sock: TcpStream, app: AppHandle, mgr: Arc<Manager>) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(8192);
    let mut tmp = [0u8; 8192];
    let head_end = loop {
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p + 4;
        }
        if buf.len() > 64 * 1024 {
            return Ok(());
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.lines();
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let mut origin = None;
    let mut len = 0usize;
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            match k.trim().to_ascii_lowercase().as_str() {
                "origin" => origin = Some(v.trim().to_string()),
                "content-length" => len = v.trim().parse().unwrap_or(0),
                _ => {}
            }
        }
    }
    let allowed = match &origin {
        None => true,
        Some(o) => o.starts_with("chrome-extension://") || o.starts_with("moz-extension://") || o.starts_with("extension://"),
    };
    let cors = origin
        .as_ref()
        .filter(|_| allowed)
        .map(|o| format!("Access-Control-Allow-Origin: {o}\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\nVary: Origin\r\n"))
        .unwrap_or_default();
    let reply = |status: &str, body: String| {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{cors}Connection: close\r\n\r\n{body}",
            body.len()
        )
    };
    if !allowed {
        sock.write_all(reply("403 Forbidden", r#"{"error":"only the anydl browser extension may add downloads"}"#.into()).as_bytes()).await?;
        return Ok(());
    }
    let resp = match (method, path) {
        ("OPTIONS", _) => reply("204 No Content", String::new()),
        ("GET", "/ping") => reply("200 OK", format!(r#"{{"app":"anydl","version":"{}"}}"#, env!("CARGO_PKG_VERSION"))),
        ("POST", "/add") => {
            if len > 4 << 20 {
                return Ok(());
            }
            while buf.len() < head_end + len {
                let n = sock.read(&mut tmp).await?;
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
            }
            match serde_json::from_slice::<Incoming>(&buf[head_end..(head_end + len).min(buf.len())]) {
                Ok(inc) if inc.url.starts_with("http") || inc.url.to_ascii_lowercase().starts_with("magnet:?") => {
                    let token = crate::jobs::now() * 1000 + (rand_small() % 1000);
                    let cookies = write_cookies(&mgr.data_dir, token, &inc.cookies);
                    let referer = inc.referer.clone().or(inc.page_url.clone());
                    externals().lock().unwrap().insert(token, External { referer, cookies });
                    let ev = LinkEvent {
                        token: Some(token),
                        url: inc.url,
                        page_url: inc.page_url,
                        title: inc.title,
                        filename: inc.filename,
                        kind: inc.kind.unwrap_or_else(|| "link".into()),
                        sniffed: inc.sniffed.into_iter().take(20).collect(),
                    };
                    show_main(&app);
                    let _ = app.emit("external-link", ev);
                    reply("200 OK", r#"{"ok":true}"#.into())
                }
                _ => reply("400 Bad Request", r#"{"error":"bad request"}"#.into()),
            }
        }
        _ => reply("404 Not Found", r#"{"error":"not found"}"#.into()),
    };
    sock.write_all(resp.as_bytes()).await?;
    Ok(())
}

fn rand_small() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos() as u64).unwrap_or(0)
}

/// Watch the clipboard: a copied file or video link pops up a toast.
pub fn watch_clipboard(app: AppHandle, mgr: Arc<Manager>) {
    std::thread::spawn(move || {
        let Ok(mut cb) = arboard::Clipboard::new() else { return };
        let mut last = cb.get_text().unwrap_or_default();
        loop {
            std::thread::sleep(Duration::from_millis(900));
            if !mgr.settings.lock().unwrap().clipboard_watch {
                continue;
            }
            let Ok(text) = cb.get_text() else { continue };
            if text == last {
                continue;
            }
            last = text.clone();
            let links = anydl::resolve::extract_links(&text);
            if links.len() != 1 || text.len() > 4000 {
                continue;
            }
            let url = &links[0];
            let name = url.split(['?', '#']).next().unwrap_or("").rsplit('/').next().unwrap_or("");
            let interesting = anydl::resolve::is_media_site(url)
                || crate::inspect::category_for(name) != "General"
                || url.to_ascii_lowercase().starts_with("magnet:");
            if interesting {
                let _ = app.emit(
                    "clipboard-link",
                    LinkEvent {
                        token: None,
                        url: url.clone(),
                        page_url: None,
                        title: None,
                        filename: None,
                        kind: "clipboard".into(),
                        sniffed: vec![],
                    },
                );
            }
        }
    });
}
