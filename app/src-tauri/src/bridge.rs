//! The link from the browser extension, and the clipboard watcher.
//!
//! Paired extension messages use AES-GCM in both directions. A receipt means
//! the encrypted request has been synced to the recoverable inbox.
use crate::jobs::Manager;
use ring::{
    aead,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use std::{fs, io::Write, path::Path};
use tauri::{AppHandle, Emitter, Manager as _};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

pub const PORT: u16 = 47321;

/// Referer and cookies that came with a link from the browser.
#[derive(Clone, Debug, Default)]
pub struct External {
    pub download: bool,
    pub referer: Option<String>,
    pub cookies: Option<PathBuf>,
    /// The browser's own User-Agent, so its logins are used under its name.
    pub user_agent: Option<String>,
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

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct VideoChoice {
    id: String,
    selected: String,
    qualities: Vec<anydl::media::Quality>,
    audio_size: Option<u64>,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
struct Incoming {
    sent: u64,
    version: Option<String>,
    url: String,
    page_url: Option<String>,
    referer: Option<String>,
    user_agent: Option<String>,
    title: Option<String>,
    filename: Option<String>,
    /// What the browser already knows about a download it hands over.
    size: Option<u64>,
    /// "video" (corner button), "link" (right-click menu), "download" (taken over).
    kind: Option<String>,
    video: Option<VideoChoice>,
    #[serde(default)]
    cookies: Vec<BrowserCookie>,
    /// Media requests the extension saw on the page (m3u8, mp4...).
    #[serde(default)]
    sniffed: Vec<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct LinkEvent {
    pub sent: Option<u64>,
    pub token: Option<u64>,
    pub url: String,
    pub page_url: Option<String>,
    pub title: Option<String>,
    pub filename: Option<String>,
    pub size: Option<u64>,
    pub kind: String,
    pub video: Option<VideoChoice>,
    pub sniffed: Vec<String>,
}

pub fn atomic(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

// Windows binds the stored pairing secret to the current user profile.
#[cfg(windows)]
fn protect(bytes: &[u8], encrypt: bool) -> anyhow::Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
    let input = CRYPT_INTEGER_BLOB { cbData: bytes.len().try_into()?, pbData: bytes.as_ptr().cast_mut() };
    let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    // Both APIs borrow input for the call and return a LocalAlloc buffer.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(&input, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        } else {
            CryptUnprotectData(&input, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let result = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(result)
    }
}

#[cfg(not(windows))]
fn protect(bytes: &[u8], _: bool) -> anyhow::Result<Vec<u8>> {
    Ok(bytes.to_vec())
}

fn key(dir: &Path) -> anyhow::Result<[u8; 32]> {
    let path = dir.join("extension.key");
    if !path.try_exists()? {
        let mut key = [0; 32];
        SystemRandom::new().fill(&mut key).map_err(|_| anyhow::anyhow!("random generation failed"))?;
        let mut f = tempfile::NamedTempFile::new_in(dir)?;
        f.write_all(&protect(&key, true)?)?;
        f.as_file().sync_all()?;
        if let Err(e) = f.persist_noclobber(&path) {
            if !path.try_exists()? {
                return Err(e.into());
            }
        }
    }
    protect(&fs::read(path)?, false)?.try_into().map_err(|_| anyhow::anyhow!("invalid extension key"))
}

pub fn pairing_code(dir: &Path) -> anyhow::Result<String> {
    Ok(key(dir)?.iter().map(|b| format!("{b:02x}")).collect())
}

fn cipher(dir: &Path) -> anyhow::Result<aead::LessSafeKey> {
    Ok(aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_256_GCM, &key(dir)?).map_err(|_| anyhow::anyhow!("invalid key"))?))
}

fn seal(dir: &Path, purpose: &str, data: &[u8]) -> anyhow::Result<Vec<u8>> {
    let mut iv = [0; 12];
    SystemRandom::new().fill(&mut iv).map_err(|_| anyhow::anyhow!("random generation failed"))?;
    let mut body = data.to_vec();
    cipher(dir)?
        .seal_in_place_append_tag(aead::Nonce::assume_unique_for_key(iv), aead::Aad::from(purpose.as_bytes()), &mut body)
        .map_err(|_| anyhow::anyhow!("encryption failed"))?;
    Ok([iv.as_slice(), &body].concat())
}

fn open(dir: &Path, purpose: &str, wire: &[u8]) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(wire.len() >= 28);
    let mut body = wire[12..].to_vec();
    let plain = cipher(dir)?
        .open_in_place(
            aead::Nonce::try_assume_unique_for_key(&wire[..12]).unwrap(),
            aead::Aad::from(purpose.as_bytes()),
            &mut body,
        )
        .map_err(|_| anyhow::anyhow!("invalid message"))?;
    Ok(plain.to_vec())
}

fn cookie_text(cookies: &[BrowserCookie]) -> String {
    let mut s = String::from("# Netscape HTTP Cookie File\n\n");
    for c in cookies {
        if [&c.name, &c.value, &c.path, &c.domain].iter().any(|v| v.chars().any(char::is_control))
            || c.domain.starts_with('#')
            || c.name.contains([';', '='])
            || c.value.contains(';')
        {
            continue;
        }
        let domain = c.domain.trim_start_matches('.');
        let prefix = if c.http_only { "#HttpOnly_" } else { "" };
        let (dot, subs) = if c.host_only { ("", "FALSE") } else { (".", "TRUE") };
        let secure = if c.secure { "TRUE" } else { "FALSE" };
        let exp = c.expiration_date.unwrap_or(0.0) as u64;
        if exp != 0 && exp <= crate::jobs::now() {
            continue;
        }
        s.push_str(&format!("{prefix}{dot}{domain}\t{subs}\t{}\t{secure}\t{exp}\t{}\t{}\n", c.path, c.name, c.value));
    }
    s
}

/// The decrypted cookies.txt of a link, in memory only.
pub fn cookie_plain(dir: &Path, path: Option<&PathBuf>) -> anyhow::Result<Option<String>> {
    let Some(path) = path else { return Ok(None) };
    anyhow::ensure!(path.parent() == Some(dir.join("cookies").as_path()), "invalid cookie location");
    Ok(Some(String::from_utf8(open(dir, "cookies", &fs::read(path)?)?)?))
}

/// A short-lived plaintext copy for external tools (yt-dlp, gallery-dl),
/// which only read cookies from a file. Removed when dropped; leftovers from
/// a crash are removed at the next start.
pub fn cookie_session(dir: &Path, path: Option<&PathBuf>) -> anyhow::Result<Option<tempfile::TempPath>> {
    let Some(bytes) = cookie_plain(dir, path)? else { return Ok(None) };
    let mut tmp = tempfile::Builder::new().prefix("session-").suffix(".txt").tempfile_in(dir.join("cookies"))?;
    tmp.write_all(bytes.as_bytes())?;
    Ok(Some(tmp.into_temp_path()))
}

pub fn clean_old_cookies(dir: &Path) {
    let folder = dir.join("cookies");
    let Ok(rd) = fs::read_dir(folder) else { return };
    for e in rd.flatten() {
        let path = e.path();
        if path.extension().is_some_and(|s| s == "txt") {
            // Migrate queued legacy cookie files. Discard interrupted temporary sessions.
            if path.file_stem().and_then(|x| x.to_str()).and_then(|x| x.parse::<u64>().ok()).is_some() {
                if let Ok(bytes) = fs::read(&path) {
                    if open(dir, "cookies", &bytes).is_ok() {
                        continue;
                    }
                    if let Ok(encrypted) = seal(dir, "cookies", &bytes) {
                        let _ = atomic(&path, &encrypted);
                    }
                }
            } else if e.file_name().to_string_lossy().starts_with("session-") {
                let _ = fs::remove_file(path);
            }
        }
    }
}

fn inbox(dir: &Path) -> PathBuf {
    dir.join("inbox")
}

// Chrome may still have a cached Moodle file after its session expires.
// Decline the handoff before creating a job if we cannot retrieve it too.
async fn check_course_file(inc: &Incoming) -> anyhow::Result<()> {
    let ua = inc.user_agent.as_deref().unwrap_or_default();
    let client = anydl::engine::make_client(ua, None)?;
    let creds = anydl::auth::Credentials::from_netscape(&cookie_text(&inc.cookies));
    let headers = crate::inspect::headers_for(inc.referer.as_deref().or(inc.page_url.as_deref()));
    let info = anydl::probe::probe_auth(&client, &inc.url, &headers, &creds, ua).await?;
    let mime = info.content_type.as_deref().unwrap_or_default().split(';').next().unwrap_or_default().trim();
    anyhow::ensure!(!mime.eq_ignore_ascii_case("text/html") && !mime.eq_ignore_ascii_case("application/xhtml+xml"));
    if let (Some(expected), Some(actual)) = (inc.size, info.total) {
        anyhow::ensure!(expected == 0 || actual == expected);
    }
    Ok(())
}

async fn accept(dir: &Path, wire: &[u8]) -> anyhow::Result<String> {
    let plain = open(dir, "add", &wire)?;
    let inc: Incoming = serde_json::from_slice(&plain)?;
    anyhow::ensure!(crate::jobs::now().abs_diff(inc.sent) <= 60);
    let url = url::Url::parse(&inc.url)?;
    anyhow::ensure!(matches!(url.scheme(), "http" | "https" | "magnet"));
    if inc.kind.as_deref() == Some("download") {
        anyhow::ensure!(inc.version.as_deref() == Some(env!("CARGO_PKG_VERSION")));
        anyhow::ensure!(matches!(url.scheme(), "http" | "https") && url.username().is_empty() && url.password().is_none());
        anyhow::ensure!(crate::inspect::from_browser(&inc.url, inc.filename.as_deref().unwrap_or(""), inc.size).is_some());
        if url.path().contains("/pluginfile.php/") {
            // Leave time for the receipt within the extension's five-second deadline.
            tokio::time::timeout(Duration::from_secs(3), check_course_file(&inc)).await??;
        }
    }
    let token = u64::from_be_bytes(wire[..8].try_into()?) >> 12;
    let folder = inbox(dir);
    fs::create_dir_all(&folder)?;
    let _lock = externals().lock().unwrap();
    let path = folder.join(format!("{token}.msg"));
    if !path.try_exists()? {
        anyhow::ensure!(!folder.join(format!("{token}.seen")).exists());
        anyhow::ensure!(
            fs::read_dir(&folder)?
                .filter_map(Result::ok)
                .filter(|e| e.path().extension().is_some_and(|x| x == "msg"))
                .take(128)
                .count()
                < 128
        );
        if !inc.cookies.is_empty() {
            fs::create_dir_all(dir.join("cookies"))?;
            let data = seal(dir, "cookies", cookie_text(&inc.cookies).as_bytes())?;
            atomic(&dir.join("cookies").join(format!("{token}.bin")), &data)?;
        }
        atomic(&path, wire)?;
    } else {
        anyhow::ensure!(fs::read(path)? == wire);
    }
    Ok(serde_json::to_string(&seal(dir, "receipt", &wire[..12])?)?)
}

pub fn pending(dir: &Path) -> anyhow::Result<Vec<LinkEvent>> {
    let mut map = externals().lock().unwrap();
    let mut links = vec![];
    let folder = inbox(dir);
    if !folder.try_exists()? {
        return Ok(vec![]);
    }
    for e in fs::read_dir(folder)?.flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "bad") {
            // Kept a week for anyone looking into it, then removed.
            if e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|age| age.as_secs() > 7 * 86400)) {
                let _ = fs::remove_file(p);
            }
            continue;
        }
        if p.extension().is_some_and(|x| x == "seen") {
            if e.metadata()?.modified()?.elapsed().is_ok_and(|age| age.as_secs() > 125) {
                let _ = fs::remove_file(p);
            }
            continue;
        }
        if !p.extension().is_some_and(|x| x == "msg") {
            continue;
        }
        let Some(token) = p.file_stem().and_then(|s| s.to_str()).and_then(|s| s.parse::<u64>().ok()) else { continue };
        // One unreadable message must not hide the others: move it aside.
        let read = fs::read(&p).map_err(anyhow::Error::from).and_then(|b| open(dir, "add", &b));
        let Some(inc) = read.ok().and_then(|plain| serde_json::from_slice::<Incoming>(&plain).ok()) else {
            if p.exists() {
                let _ = fs::rename(&p, p.with_extension("bad"));
            }
            continue;
        };
        let cookies = (!inc.cookies.is_empty()).then(|| dir.join("cookies").join(format!("{token}.bin")));
        let referer = inc.referer.or_else(|| inc.page_url.clone());
        let user_agent = inc.user_agent.filter(|u| !u.is_empty() && u.len() <= 512 && u.bytes().all(|b| (b' '..=b'~').contains(&b)));
        map.insert(token, External { referer, cookies, user_agent, download: inc.kind.as_deref() == Some("download") });
        links.push((
            inc.sent,
            LinkEvent {
                sent: Some(inc.sent),
                token: Some(token),
                url: inc.url,
                page_url: inc.page_url,
                title: inc.title,
                filename: inc.filename,
                size: inc.size,
                video: inc.video,
                kind: inc.kind.unwrap_or_else(|| "link".into()),
                sniffed: inc.sniffed.into_iter().take(20).collect(),
            },
        ));
    }
    links.sort_by_key(|v| v.0);
    Ok(links.into_iter().map(|v| v.1).collect())
}

pub fn dismiss(dir: &Path, token: u64) -> anyhow::Result<()> {
    let mut map = externals().lock().unwrap();
    let folder = inbox(dir);
    atomic(&folder.join(format!("{token}.seen")), b"")?;
    fs::remove_file(folder.join(format!("{token}.msg")))?;
    map.remove(&token);
    Ok(())
}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

#[derive(Deserialize)]
struct Watch {
    sent: u64,
    token: u64,
}

fn watch(mgr: &Manager, route: &str, wire: &[u8]) -> anyhow::Result<String> {
    use crate::jobs::Status;
    let dir = &mgr.data_dir;
    let req: Watch = serde_json::from_slice(&open(dir, route, wire)?)?;
    anyhow::ensure!(crate::jobs::now().abs_diff(req.sent) <= 30);
    let state = match mgr.browser_job(req.token) {
        None if inbox(dir).join(format!("{}.msg", req.token)).try_exists()? => "confirming",
        None => "cancelled",
        Some(j) => match j.status {
            Status::Done => "done",
            Status::Paused => "paused",
            Status::Error => "failed",
            Status::Running if j.done > 0 => "receiving",
            Status::Later => "paused",
            _ => "waiting",
        }
    };
    let payload = [&wire[..12], state.as_bytes()].concat();
    Ok(serde_json::to_string(&seal(dir, "receipt", &payload)?)?)
}

pub async fn serve(app: AppHandle, mgr: Arc<Manager>) {
    let listener = match TcpListener::bind(("127.0.0.1", PORT)).await {
        Ok(l) => l,
        Err(_) => return, // another copy is running; it owns the port
    };
    let slots = Arc::new(tokio::sync::Semaphore::new(16));
    loop {
        let Ok((sock, _)) = listener.accept().await else { continue };
        let Ok(permit) = slots.clone().try_acquire_owned() else { continue };
        let (app, mgr) = (app.clone(), mgr.clone());
        tokio::spawn(async move {
            let _permit = permit;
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
        None => true, // Still requires authenticated ciphertext for /add.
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
        sock.write_all(
            reply("403 Forbidden", r#"{"error":"only the anydl browser extension may add downloads"}"#.into()).as_bytes(),
        )
        .await?;
        return Ok(());
    }
    let resp = match (method, path) {
        ("OPTIONS", _) => reply("204 No Content", String::new()),
        ("POST", "/add" | "/ping" | "/watch" | "/version") => {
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
            if buf.len() != head_end + len {
                return Ok(());
            }
            let wire = &buf[head_end..];
            if path == "/version" {
                match open(&mgr.data_dir, "version", wire).and_then(|_| {
                    seal(&mgr.data_dir, "receipt", &[&wire[..12], env!("CARGO_PKG_VERSION").as_bytes()].concat())
                }) {
                    Ok(receipt) => reply("200 OK", serde_json::to_string(&receipt).unwrap()),
                    Err(_) => reply("403 Forbidden", "{}".into()),
                }
            } else if path == "/watch" {
                match watch(&mgr, &path[1..], wire) {
                    Ok(receipt) => reply("200 OK", receipt),
                    Err(_) => reply("403 Forbidden", "{}".into()),
                }
            } else if path == "/ping" {
                match open(&mgr.data_dir, "ping", wire).and_then(|_| seal(&mgr.data_dir, "receipt", &wire[..12])) {
                    Ok(receipt) => reply("200 OK", serde_json::to_string(&receipt).unwrap()),
                    Err(_) => reply("403 Forbidden", "{}".into()),
                }
            } else {
                match accept(&mgr.data_dir, wire).await {
                    Ok(receipt) => {
                        show_main(&app);
                        if open(&mgr.data_dir, "add", wire).ok()
                            .and_then(|p| serde_json::from_slice::<Incoming>(&p).ok())
                            .is_some_and(|i| i.version.as_deref() != Some(env!("CARGO_PKG_VERSION"))) {
                            let _ = app.emit("extension-outdated", ());
                        }
                        let _ = app.emit("inbox-changed", ());
                        reply("200 OK", receipt)
                    }
                    Err(_) => reply("403 Forbidden", "{}".into()),
                }
            }
        }
        _ => reply("404 Not Found", r#"{"error":"not found"}"#.into()),
    };
    sock.write_all(resp.as_bytes()).await?;
    Ok(())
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
                        sent: None,
                        token: None,
                        url: url.clone(),
                        page_url: None,
                        title: None,
                        filename: None,
                        size: None,
                        video: None,
                        kind: "clipboard".into(),
                        sniffed: vec![],
                    },
                );
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn moodle_handoff_keeps_original_when_session_returns_login_page() {
        for valid in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let dir = folder.path();
            let server = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
            let url = format!("http://{}/pluginfile.php/1/lecture.pdf", server.local_addr().unwrap());
            let responder = tokio::spawn(async move {
                for probe in [true, false] {
                    let (mut s, _) = server.accept().await.unwrap();
                    let mut buf = [0; 8192];
                    let n = s.read(&mut buf).await.unwrap();
                    let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                    assert!(req.contains("cookie: session=abc"));
                    assert_eq!(req.contains("range: bytes=0-0"), probe);
                    let reply = if probe {
                        "407 Denied\r\nContent-Length: 0\r\n\r\n"
                    } else if valid {
                        "200 OK\r\nContent-Type: application/pdf\r\nContent-Length: 5\r\n\r\n%PDF-"
                    } else {
                        "200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<html>Login</html>"
                    };
                    s.write_all(format!("HTTP/1.1 {reply}").as_bytes()).await.unwrap();
                }
            });
            let body = serde_json::json!({"url":url,"sent":crate::jobs::now(),"userAgent":"Browser/1",
                "kind":"download","version":env!("CARGO_PKG_VERSION"),"filename":"lecture.pdf","size":5,
                "cookies":[{"domain":"127.0.0.1","name":"session","value":"abc","hostOnly":true}]});
            let wire = seal(dir, "add", body.to_string().as_bytes()).unwrap();
            assert_eq!(accept(dir, &wire).await.is_ok(), valid);
            responder.await.unwrap();
            assert_eq!(pending(dir).unwrap().len(), usize::from(valid));
        }
    }
    #[tokio::test]
    async fn authenticated_inbox_survives_restart_and_rejects_replay() {
        let folder = tempfile::tempdir().unwrap();
        let dir = folder.path();
        let body = serde_json::json!({"url":"https://example.org/data","sent":crate::jobs::now(),
          "cookies":[{"domain":"example.org","name":"sid","value":"super-secret","secure":true,"hostOnly":true}]});
        let wire = seal(dir, "add", body.to_string().as_bytes()).unwrap();
        let mut fake = wire.clone();
        fake[15] ^= 1;
        assert!(accept(dir, &fake).await.is_err());
        assert!(accept(dir, &body.to_string().into_bytes()).await.is_err());
        let reply: Vec<u8> = serde_json::from_str(&accept(dir, &wire).await.unwrap()).unwrap();
        assert_eq!(open(dir, "receipt", &reply).unwrap(), wire[..12]);
        accept(dir, &wire).await.unwrap();
        let links = pending(dir).unwrap();
        assert_eq!(links.len(), 1);
        let token = links[0].token.unwrap();
        externals().lock().unwrap().remove(&token);
        assert_eq!(pending(dir).unwrap().len(), 1);
        let path = externals().lock().unwrap()[&token].cookies.clone().unwrap();
        assert!(!String::from_utf8_lossy(&fs::read(&path).unwrap()).contains("super-secret"));
        let session = cookie_session(dir, Some(&path)).unwrap().unwrap();
        let plain = session.to_path_buf();
        assert!(fs::read_to_string(&plain).unwrap().contains("super-secret"));
        drop(session);
        assert!(!plain.exists());
        dismiss(dir, token).unwrap();
        assert!(accept(dir, &wire).await.is_err());
        assert!(pending(dir).unwrap().is_empty());
    }

    /// Registration-only sites (dataset pages, course files): the file needs
    /// the browser's session cookie, and the browser's name with it.
    #[tokio::test(flavor = "multi_thread")]
    async fn signed_in_browser_download_works_like_in_the_browser() {
        const FILE: &[u8] = b"a,b\n1,2\n";
        let server = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let url = format!("http://{}/download.php?file=CSVs%2Fx.csv", server.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let (mut s, _) = server.accept().await.unwrap();
                let mut buf = vec![0; 8192];
                let n = s.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                let ok = req.contains("cookie: token=abc") && req.contains("user-agent: testbrowser/1");
                let head = if ok {
                    format!("200 OK\r\nContent-Type: text/csv\r\nContent-Length: {}", FILE.len())
                } else {
                    "403 Forbidden\r\nContent-Length: 0".into()
                };
                s.write_all(format!("HTTP/1.1 {head}\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
                if ok {
                    s.write_all(FILE).await.unwrap();
                }
            }
        });

        let folder = tempfile::tempdir().unwrap();
        let dir = folder.path();
        let body = serde_json::json!({"url": url, "sent": crate::jobs::now(), "userAgent": "TestBrowser/1",
          "kind":"download", "version":env!("CARGO_PKG_VERSION"), "filename":"x.csv", "size":FILE.len(),
          "cookies": [{"domain":"127.0.0.1","name":"Token","value":"abc","hostOnly":true,"httpOnly":true}]});
        accept(dir, &seal(dir, "add", body.to_string().as_bytes()).unwrap()).await.unwrap();
        let token = pending(dir).unwrap()[0].token.unwrap();
        let ext = externals().lock().unwrap()[&token].clone();
        assert!(ext.download);
        assert_eq!(pending(dir).unwrap()[0].filename.as_deref(), Some("x.csv"));
        let session = cookie_session(dir, ext.cookies.as_ref()).unwrap().unwrap();
        let creds = crate::jobs::credentials_from(Some(&session));

        let none = Default::default();
        assert!(crate::jobs::identities(None, &none).iter().all(|(_, c)| !c.is_private()));
        let ids = crate::jobs::identities(ext.user_agent.as_deref(), &creds);
        // The login only ever goes out under the browser's own name.
        assert!(ids.iter().all(|(ua, c)| c.is_private() == (ua == "TestBrowser/1")));
        let (ua, c) = &ids[0];
        let client = anydl::engine::make_client(ua, None).unwrap();
        let headers = Default::default();
        assert!(anydl::probe::probe_auth(&client, &url, &headers, &none, ua).await.is_err());
        let info = anydl::probe::probe_auth(&client, &url, &headers, c, ua).await.unwrap();
        let opts = anydl::engine::Options { credentials: c.clone(), user_agent: ua.clone(), ..Default::default() };
        let global = anydl::engine::Global::new(4, None);
        let pb = indicatif::ProgressBar::hidden();
        let out = anydl::engine::download(&client, &info, dir, Some("x.csv"), &opts, &global, &pb).await.unwrap();
        assert_eq!(fs::read(out.path).unwrap(), FILE);
    }

    #[tokio::test]
    async fn damaged_inbox_message_does_not_hide_the_others() {
        let folder = tempfile::tempdir().unwrap();
        let dir = folder.path();
        let send = async |url: &str| {
            let body = serde_json::json!({"url": url, "sent": crate::jobs::now()});
            accept(dir, &seal(dir, "add", body.to_string().as_bytes()).unwrap()).await.unwrap();
        };
        send("https://example.org/a").await;
        std::fs::write(inbox(dir).join("5.msg"), b"garbage").unwrap();
        // Valid encryption, invalid content.
        std::fs::write(inbox(dir).join("6.msg"), seal(dir, "add", b"{not json").unwrap()).unwrap();
        send("https://example.org/b").await;
        let links = pending(dir).unwrap();
        let mut urls: Vec<&str> = links.iter().map(|l| l.url.as_str()).collect();
        urls.sort();
        assert_eq!(urls, ["https://example.org/a", "https://example.org/b"]);
        assert!(inbox(dir).join("5.bad").exists() && inbox(dir).join("6.bad").exists());
        assert!(!inbox(dir).join("5.msg").exists());
        assert_eq!(pending(dir).unwrap().len(), 2);
    }
}
