//! The separate programs video sites and galleries need: yt-dlp, FFmpeg,
//! Deno and gallery-dl. anydl doesn't ship them. When one is needed, and the
//! user agrees, it is fetched from its own project's release page, checked
//! against the SHA-256 below and put in the tools folder.

use crate::{engine, probe};
use anyhow::{anyhow, bail, Context, Result};
use indicatif::ProgressBar;
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// One program, at one exact version.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ToolSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub version: &'static str,
    /// What anydl uses it for.
    pub purpose: &'static str,
    /// License of the packaged program (not only of its source code).
    pub license: &'static str,
    pub license_url: &'static str,
    pub home: &'static str,
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    #[serde(skip)]
    unpack: Unpack,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Unpack {
    /// The download is the program itself.
    Exe,
    /// A zip holding this one program.
    ZipExe,
    /// FFmpeg's zip: programs and libraries in `bin`, plus its license.
    Ffmpeg,
}

/// Needed for video and audio sites.
pub const VIDEO: [&str; 3] = ["yt-dlp", "ffmpeg", "deno"];
/// Needed for image galleries.
pub const GALLERY: [&str; 1] = ["gallery-dl"];

/// When changing a version: take the size and digest from the release page,
/// and pick an FFmpeg build from the end of a month (BtbN removes the daily
/// ones after about two weeks and keeps month-end ones for about two years).
pub static TOOLS: [ToolSpec; 4] = [
    ToolSpec {
        id: "yt-dlp",
        name: "yt-dlp",
        version: "2026.12.12",
        purpose: "finds the video and audio on a page",
        license: "GPL-3.0-or-later (packaged program)",
        license_url: "https://github.com/yt-dlp/yt-dlp/blob/2026.12.12/README.md#license",
        home: "https://github.com/yt-dlp/yt-dlp",
        url: "https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp.exe",
        size: 23_676_803,
        sha256: "4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6",
        unpack: Unpack::Exe,
    },
    ToolSpec {
        id: "ffmpeg",
        name: "FFmpeg",
        version: "9.1 (2026-11-30)",
        purpose: "joins video with sound and makes MP3s",
        license: "LGPL-3.0-or-later",
        license_url: "https://www.ffmpeg.org/legal.html",
        home: "https://github.com/BtbN/FFmpeg-Builds",
        url: "https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-11-30-12-45/ffmpeg-n9.1-7-gb19b76de55-win64-lgpl-shared-9.1.zip",
        size: 82_792_900,
        sha256: "6a8af335105d39a89a4314b03d913e5e2d37a54301ba3c88e9d4a02b04fdced7",
        unpack: Unpack::Ffmpeg,
    },
    ToolSpec {
        id: "deno",
        name: "Deno",
        version: "2.9.9",
        purpose: "runs the scripts YouTube needs",
        license: "MIT",
        license_url: "https://github.com/denoland/deno/blob/v2.9.9/LICENSE.md",
        home: "https://github.com/denoland/deno",
        url: "https://github.com/denoland/deno/releases/download/v2.9.9/deno-x86_64-pc-windows-msvc.zip",
        size: 44_360_302,
        sha256: "efdeb5d780faba02b4af2dddaaae6b360c188f97f0e43774df56e0240b7aeade",
        unpack: Unpack::ZipExe,
    },
    ToolSpec {
        id: "gallery-dl",
        name: "gallery-dl",
        version: "2026.12.17",
        purpose: "finds the pictures in image galleries",
        license: "GPL-2.0",
        license_url: "https://github.com/mikf/gallery-dl/blob/master/LICENSE",
        home: "https://github.com/gdl-org/builds",
        url: "https://github.com/gdl-org/builds/releases/download/2026.12.17/gallery-dl_windows.exe",
        size: 23_444_015,
        sha256: "ccebe2c15db46088a0295040ff2324fcbd9f93a87ad399a1a11d4964a7138168",
        unpack: Unpack::Exe,
    },
];

pub fn spec(id: &str) -> Option<&'static ToolSpec> {
    TOOLS.iter().find(|t| t.id == id)
}

/// Where anydl installs the tools: $ANYDL_TOOLS, or the app's local data.
pub fn managed_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("ANYDL_TOOLS").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(d));
    }
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("dev.anydl.desktop").join("tools"))
}

/// Download, check and install one tool into `dir`. Stops with
/// [`engine::Paused`] when `opts.live` is cancelled; calling again continues
/// the same download.
pub async fn install(
    tool: &ToolSpec,
    dir: &Path,
    opts: &engine::Options,
    global: &engine::Global,
    pb: &ProgressBar,
) -> Result<()> {
    if !cfg!(all(windows, target_arch = "x86_64")) {
        bail!("anydl can only install {} on 64-bit Windows; please install it yourself", tool.name);
    }
    std::fs::create_dir_all(dir).with_context(|| format!("can't create {}", dir.display()))?;
    let stage = |s: &str| {
        if let Some(l) = &opts.live {
            l.set_stage(s);
        }
    };
    let ext = if tool.unpack == Unpack::Exe { "exe" } else { "zip" };
    let file_name = format!("{}-{}.{ext}", tool.id, &tool.sha256[..12]);
    let ready = dir.join(&file_name);
    // Left by an install that was stopped after the download.
    if ready.exists() && !matches_sha(&ready, tool.sha256).await? {
        std::fs::remove_file(&ready)?;
    }
    if !ready.exists() {
        stage("Downloading");
        let client = engine::make_client(&opts.user_agent, None)?;
        let info = probe::probe(&client, tool.url)
            .await
            .with_context(|| format!("couldn't download {} from {}", tool.name, tool.home))?;
        let got = engine::download(&client, &info, dir, Some(&file_name), opts, global, pb)
            .await
            .map_err(|e| if engine::is_paused(&e) { e } else { e.context(format!("couldn't download {}", tool.name)) })?;
        stage("Checking");
        if !matches_sha(&got.path, tool.sha256).await? {
            let _ = std::fs::remove_file(&got.path);
            bail!("{} doesn't match its published SHA-256, so it was deleted and not installed", tool.name);
        }
        // Proven to be the maker's own file, so Windows needn't ask about it.
        #[cfg(windows)]
        let _ = std::fs::remove_file(format!("{}:Zone.Identifier", got.path.display()));
        if got.path != ready {
            rename(&got.path, &ready).await?;
        }
    }
    stage("Installing");
    let (t, d, r) = (tool.clone(), dir.to_path_buf(), ready.clone());
    let staged = tokio::task::spawn_blocking(move || unpack(&t, &r, &d)).await??;
    let target = target(tool, dir);
    if target.is_dir() {
        std::fs::remove_dir_all(&target).with_context(|| format!("can't replace {}", target.display()))?;
    }
    rename(&staged.path().join("new"), &target).await?;
    let _ = std::fs::remove_file(&ready);
    Ok(())
}

fn target(tool: &ToolSpec, dir: &Path) -> PathBuf {
    if tool.unpack == Unpack::Ffmpeg {
        dir.join("ffmpeg")
    } else {
        dir.join(format!("{}.exe", tool.id))
    }
}

async fn matches_sha(path: &Path, want: &str) -> Result<bool> {
    let f = std::fs::File::open(path)?;
    let got = tokio::task::spawn_blocking(move || crate::mirrors::sha256_reader(f)).await??;
    Ok(got.eq_ignore_ascii_case(want))
}

/// Antivirus often holds a new program open for a moment.
async fn rename(from: &Path, to: &Path) -> Result<()> {
    let mut tries = 0;
    loop {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(_) if tries < 20 => {
                tries += 1;
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            Err(e) => return Err(e).with_context(|| format!("can't write {}", to.display())),
        }
    }
}

/// Puts the finished tool at `<returned folder>/new`, so a half-unpacked one
/// is never seen as installed.
fn unpack(tool: &ToolSpec, file: &Path, dir: &Path) -> Result<tempfile::TempDir> {
    let tmp = tempfile::Builder::new().prefix(".new-").tempdir_in(dir)?;
    let new = tmp.path().join("new");
    if tool.unpack == Unpack::Exe {
        std::fs::copy(file, &new)?;
        return Ok(tmp);
    }
    let mut zip = zip::ZipArchive::new(std::fs::File::open(file)?).context("the downloaded zip can't be read")?;
    let mut found = false;
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let path = entry.name()?.into_owned();
        // Only the last part is used, so an entry can't leave the folder.
        let Some(to) = wanted(tool, &path) else { continue };
        let out = if tool.unpack == Unpack::Ffmpeg {
            std::fs::create_dir_all(&new)?;
            new.join(to)
        } else {
            new.clone()
        };
        let (limit, size) = (1u64 << 30, entry.size());
        if size > limit {
            bail!("{path} in the zip is too big");
        }
        let mut f = std::fs::File::create(&out)?;
        std::io::copy(&mut entry.take(limit), &mut f).with_context(|| format!("{path} in the zip is damaged"))?;
        found |= path.ends_with(&format!("{}.exe", tool.id));
    }
    if !found {
        return Err(anyhow!("{}.exe isn't in the downloaded zip", tool.id));
    }
    Ok(tmp)
}

/// The file name to unpack a zip entry as, or None to leave it out.
fn wanted<'a>(tool: &ToolSpec, path: &'a str) -> Option<&'a str> {
    let mut parts = path.rsplit('/');
    let name = parts.next().filter(|n| !n.is_empty() && !n.contains(['\\', ':']) && *n != "..")?;
    let folder = parts.next().unwrap_or("");
    let keep = match tool.unpack {
        Unpack::Exe => false,
        Unpack::ZipExe => name == format!("{}.exe", tool.id),
        Unpack::Ffmpeg => {
            name == "LICENSE.txt"
                || (folder == "bin" && name != "ffplay.exe" && (name.ends_with(".exe") || name.ends_with(".dll")))
        }
    };
    keep.then_some(name)
}

/// Options for [`install`]: no mirror search, since the source must stay the
/// official one.
pub fn options(live: Option<Arc<engine::Live>>) -> engine::Options {
    engine::Options {
        user_agent: concat!("anydl/", env!("CARGO_PKG_VERSION")).into(),
        mirrors: false,
        live,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn specs_are_pinned_and_official() {
        for t in &TOOLS {
            assert_eq!(t.sha256.len(), 64, "{}", t.id);
            assert!(t.sha256.bytes().all(|b| b.is_ascii_hexdigit()));
            assert!(t.url.starts_with("https://github.com/") && !t.url.contains("/latest/"), "{}", t.url);
            assert!(VIDEO.contains(&t.id) || GALLERY.contains(&t.id));
        }
        assert!(VIDEO.iter().chain(&GALLERY).all(|id| spec(id).is_some()));
    }

    fn zip_with(path: &Path, entries: &[(&str, &str)]) {
        let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (n, body) in entries {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(body.as_bytes()).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn unpacks_only_what_is_needed_and_stays_inside() {
        let d = tempfile::tempdir().unwrap();
        let z = d.path().join("f.zip");
        zip_with(
            &z,
            &[
                ("b/bin/ffmpeg.exe", "F"),
                ("b/bin/ffplay.exe", "no"),
                ("b/bin/avcodec-1.dll", "D"),
                ("b/bin/..\\..\\evil.dll", "no"),
                ("b/doc/x.html", "no"),
                ("b/LICENSE.txt", "L"),
            ],
        );
        let out = unpack(spec("ffmpeg").unwrap(), &z, d.path()).unwrap();
        let mut names: Vec<_> = std::fs::read_dir(out.path().join("new"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, ["LICENSE.txt", "avcodec-1.dll", "ffmpeg.exe"]);
        assert!(!d.path().join("evil.dll").exists());
    }

    #[test]
    fn a_zip_without_the_program_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let z = d.path().join("f.zip");
        zip_with(&z, &[("readme.txt", "hi")]);
        assert!(unpack(spec("deno").unwrap(), &z, d.path()).is_err());
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[tokio::test]
    async fn installs_a_good_file_and_rejects_a_changed_one() {
        use crate::mirrors::sha256_reader;
        let body = b"pretend program";
        let d = tempfile::tempdir().unwrap();
        let mut f = tempfile::tempfile().unwrap();
        f.write_all(body).unwrap();
        let good: &'static str = Box::leak(sha256_reader(f).unwrap().into_boxed_str());
        // Already downloaded: installs with no network (the link leads nowhere).
        let mut t = spec("yt-dlp").unwrap().clone();
        t.url = "http://127.0.0.1:9/yt-dlp.exe";
        t.sha256 = good;
        let ready = d.path().join(format!("yt-dlp-{}.exe", &good[..12]));
        let (o, g, pb) = (options(None), engine::Global::new(4, None), ProgressBar::hidden());
        std::fs::write(&ready, b"changed program").unwrap();
        assert!(install(&t, d.path(), &o, &g, &pb).await.is_err());
        assert!(!ready.exists() && !d.path().join("yt-dlp.exe").exists());
        std::fs::write(&ready, body).unwrap();
        install(&t, d.path(), &o, &g, &pb).await.unwrap();
        assert_eq!(std::fs::read(d.path().join("yt-dlp.exe")).unwrap(), body);
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1, "no leftovers");
    }
}
