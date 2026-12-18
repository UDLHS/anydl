//! Make Windows open magnet links and .torrent files with anydl, so a magnet
//! button on any torrent site starts a download even without the extension
//! or while anydl is closed. Another app's handler is never replaced.

use std::process::Command;

#[cfg(windows)]
fn reg(args: &[&str]) -> Option<String> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let o = Command::new("reg").args(args).creation_flags(NO_WINDOW).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}
#[cfg(not(windows))]
fn reg(_: &[&str]) -> Option<String> {
    None
}

/// The default value of a key ("(Default)    REG_SZ    value").
fn default_of(key: &str) -> Option<String> {
    let out = reg(&["query", key, "/ve"])?;
    let line = out.lines().find(|l| l.contains("REG_SZ") || l.contains("REG_EXPAND_SZ"))?;
    let v = line.split("REG_").nth(1)?.split_once(char::is_whitespace)?.1.trim().to_string();
    (!v.is_empty() && v != "(value not set)").then_some(v)
}

fn set(key: &str, name: Option<&str>, value: &str) {
    let mut a = vec!["add", key];
    match name {
        Some(n) => a.extend(["/v", n]),
        None => a.push("/ve"),
    }
    a.extend(["/d", value, "/f"]);
    let _ = reg(&a);
}

/// A build run from the source folder (target\release), not the installed
/// copy: it must not take over what the installed copy registered.
pub fn is_dev_build() -> bool {
    std::env::current_exe().map(|p| p.to_string_lossy().to_ascii_lowercase().contains(r"\target\")).unwrap_or(true)
}

fn ours(v: &Option<String>) -> bool {
    match v.as_deref() {
        None => true,
        Some(v) => v.to_ascii_lowercase().contains("anydl") && !(is_dev_build() && !v.to_ascii_lowercase().contains(r"\target\")),
    }
}

const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

/// Start (in the tray) when Windows starts. Only the installed copy does this.
pub fn set_autostart(on: bool) {
    if is_dev_build() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    if on {
        set(RUN, Some("anydl"), &format!("\"{}\" --tray", exe.display()));
    } else {
        let _ = reg(&["delete", RUN, "/v", "anydl", "/f"]);
    }
}

pub fn register() {
    let Ok(exe) = std::env::current_exe() else { return };
    // The installed copy owns the "Open with" entries; a source build only
    // fills them when nothing is there yet.
    if is_dev_build() && default_of(r"HKCU\Software\Classes\anydl.torrent\shell\open\command").is_some_and(|v| !v.to_ascii_lowercase().contains(r"\target\")) {
        return;
    }
    let exe = exe.display().to_string();
    let open = format!("\"{exe}\" \"%1\"");
    let icon = format!("\"{exe}\",0");

    // Listed in Settings > Default apps, so you can pick anydl there for
    // magnet links and .torrent files (Windows won't let apps take a
    // default you already chose, e.g. qBittorrent).
    let m = r"HKCU\Software\Classes\anydl.magnet";
    set(m, None, "URL:Magnet link");
    set(m, Some("URL Protocol"), "");
    set(&format!(r"{m}\DefaultIcon"), None, &icon);
    set(&format!(r"{m}\shell\open\command"), None, &open);
    let c = r"HKCU\Software\anydl\Capabilities";
    set(c, Some("ApplicationName"), "anydl");
    set(c, Some("ApplicationDescription"), "anydl download manager: files, videos and torrents");
    set(&format!(r"{c}\URLAssociations"), Some("magnet"), "anydl.magnet");
    set(&format!(r"{c}\FileAssociations"), Some(".torrent"), "anydl.torrent");
    set(r"HKCU\Software\RegisteredApplications", Some("anydl"), r"Software\anydl\Capabilities");

    // magnet: links with no app at all. HKCR shows what any app registered.
    if ours(&default_of(r"HKCR\magnet\shell\open\command")) {
        let k = r"HKCU\Software\Classes\magnet";
        set(k, None, "URL:Magnet link");
        set(k, Some("URL Protocol"), "");
        set(&format!(r"{k}\DefaultIcon"), None, &icon);
        set(&format!(r"{k}\shell\open\command"), None, &open);
    }

    // .torrent files: always offered in "Open with"; the default only if
    // nothing else has it.
    let p = r"HKCU\Software\Classes\anydl.torrent";
    set(p, None, "Torrent file");
    set(&format!(r"{p}\DefaultIcon"), None, &icon);
    set(&format!(r"{p}\shell\open\command"), None, &open);
    set(r"HKCU\Software\Classes\.torrent\OpenWithProgids", Some("anydl.torrent"), "");
    if ours(&default_of(r"HKCR\.torrent")) {
        set(r"HKCU\Software\Classes\.torrent", None, "anydl.torrent");
    }
}

/// The name of the app Windows opens magnet links with, as Windows itself
/// answers it ("qBittorrent", "anydl", or "Pick an app" when it will ask).
#[cfg(windows)]
pub fn magnet_default() -> Option<String> {
    use windows_sys::Win32::UI::Shell::{AssocQueryStringW, ASSOCF_IS_PROTOCOL, ASSOCSTR_FRIENDLYAPPNAME};
    let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (assoc, verb) = (w("magnet"), w("open"));
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    let hr = unsafe { AssocQueryStringW(ASSOCF_IS_PROTOCOL, ASSOCSTR_FRIENDLYAPPNAME, assoc.as_ptr(), verb.as_ptr(), buf.as_mut_ptr(), &mut len) };
    if hr != 0 {
        return None;
    }
    let s = String::from_utf16_lossy(&buf[..len.saturating_sub(1) as usize]);
    Some(s.trim_end_matches('\0').to_string()).filter(|s| !s.is_empty())
}
#[cfg(not(windows))]
pub fn magnet_default() -> Option<String> {
    None
}

/// Open Settings > Default apps > anydl.
pub fn open_default_apps() {
    let _ = Command::new("explorer.exe").arg("ms-settings:defaultapps?registeredAppUser=anydl").spawn();
}

/// A magnet link or .torrent file among the program's arguments.
pub fn link_in(args: &[String]) -> Option<String> {
    args.iter()
        .skip(1)
        .map(|a| a.trim().trim_matches('"').to_string())
        .find(|a| a.to_ascii_lowercase().starts_with("magnet:?") || (a.to_ascii_lowercase().ends_with(".torrent") && std::path::Path::new(a).is_file()))
}
