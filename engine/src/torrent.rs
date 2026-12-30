//! Phase 6: torrents (magnet links, .torrent files and links to them).
//!
//! librqbit does the BitTorrent work (DHT, trackers, TCP + uTP peers,
//! piece checking). We keep the same job model as HTTP downloads: a
//! download runs until it finishes or is paused. Pausing removes the
//! torrent from the session but keeps its files; starting again re-checks
//! what's on disk and only fetches the missing pieces.

use std::net::{Ipv6Addr, SocketAddr};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, ListenerMode, ListenerOptions, Session,
    SessionOptions, ValidatedTorrentMetaV1Info,
};

use crate::engine::{Live, Paused};

/// Fixed port so the router mapping (UPnP) stays the same between runs.
pub const LISTEN_PORT: u16 = 47322;

/// How long to wait for a magnet link's file list from other peers.
const METADATA_TIMEOUT: Duration = Duration::from_secs(90);

pub fn is_torrent(link: &str) -> bool {
    let l = link.trim().to_ascii_lowercase();
    l.starts_with("magnet:?")
        || l.split(['?', '#']).next().unwrap_or("").ends_with(".torrent")
        // A bare info hash.
        || (l.len() == 40 && l.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct TorrentFile {
    pub index: usize,
    pub path: String,
    pub size: u64,
}

#[derive(Debug, Clone)]
pub struct TorrentInfo {
    pub name: String,
    pub info_hash: String,
    pub total: u64,
    pub files: Vec<TorrentFile>,
    /// The full .torrent file: saved so starting it later needs no peers
    /// to fetch the file list again.
    pub torrent_bytes: Vec<u8>,
    /// More than one file: downloaded into a folder named after the torrent.
    pub multi: bool,
}

pub struct Torrents {
    session: Arc<Session>,
}

impl Torrents {
    /// `state_dir` keeps the DHT routing table between runs (faster start).
    /// `upnp` asks the router to open our port, so more peers can connect.
    pub async fn new(state_dir: &Path, default_out: &Path, upnp: bool) -> Result<Self> {
        std::fs::create_dir_all(state_dir).ok();
        let mk = |port: u16| SessionOptions {
            listen: Some(ListenerOptions {
                mode: ListenerMode::TcpAndUtp,
                listen_addr: SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)),
                enable_upnp_port_forwarding: upnp,
                ..Default::default()
            }),
            client_name_and_version: Some(concat!("anydl ", env!("CARGO_PKG_VERSION")).into()),
            peer_limit: Some(200),
            ..Default::default()
        };
        let session = match Session::new_with_opts(default_out.to_path_buf(), mk(LISTEN_PORT)).await {
            Ok(s) => s,
            // Port taken (another client?): any free port still works.
            Err(_) => Session::new_with_opts(default_out.to_path_buf(), mk(0))
                .await
                .context("couldn't start the torrent engine")?,
        };
        Ok(Torrents { session })
    }

    /// Download speed limit in bytes per second (None = unlimited).
    pub fn set_limit(&self, bps: Option<u64>) {
        let bps = bps.and_then(|b| NonZeroU32::new(b.min(u32::MAX as u64) as u32));
        self.session.ratelimits.set_download_bps(bps);
    }

    /// Read a torrent's name and file list without downloading. For magnet
    /// links this asks other peers for the file list, which can take a while.
    pub async fn inspect(&self, src: &str) -> Result<TorrentInfo> {
        let add = source(src).await?;
        let fut = self.session.add_torrent(
            add,
            Some(AddTorrentOptions { list_only: true, ..Default::default() }),
        );
        let resp = tokio::time::timeout(METADATA_TIMEOUT, fut)
            .await
            .map_err(|_| anyhow!("no peers answered in {} s: the torrent may be dead", METADATA_TIMEOUT.as_secs()))??;
        let AddTorrentResponse::ListOnly(r) = resp else {
            bail!("this torrent is already being downloaded");
        };
        let (name, files, multi) = layout(&r.info, &r.info_hash.as_string())?;
        Ok(TorrentInfo {
            total: files.iter().map(|f| f.size).sum(),
            multi,
            name,
            info_hash: r.info_hash.as_string(),
            files,
            torrent_bytes: r.torrent_bytes.to_vec(),
        })
    }

    /// Download into `dir` (a folder named after the torrent when it has
    /// several files). `only` picks files by index; None = all. Returns the
    /// file or folder that was saved. Stops with [`Paused`] when `live.cancel`
    /// is set; files stay on disk and the next call continues.
    pub async fn download(
        &self,
        src: &str,
        dir: &Path,
        only: Option<Vec<usize>>,
        fresh: bool,
        live: Arc<Live>,
    ) -> Result<PathBuf> {
        live.set_stage("Reading torrent");
        let info = self.inspect(src).await?;
        let out = if info.multi { dir.join(&info.name) } else { dir.to_path_buf() };
        let wanted: Vec<&TorrentFile> = match &only {
            Some(ids) => info.files.iter().filter(|f| ids.contains(&f.index)).collect(),
            None => info.files.iter().collect(),
        };
        if wanted.is_empty() {
            bail!("no files picked");
        }
        let result = if info.multi {
            out.clone()
        } else {
            out.join(Path::new(&info.files[0].path))
        };

        // A new download never writes into files that are already there (the
        // torrent engine would overwrite them). A resumed one continues its own.
        if fresh && result.exists() {
            bail!("\"{}\" already exists in that folder: pick another folder or remove it first", result.display());
        }
        *live.path.lock().unwrap() = Some(result.clone());

        // Never delete a file that was there before we started.
        let existed: Vec<usize> = info
            .files
            .iter()
            .filter(|f| out.join(Path::new(&f.path)).exists())
            .map(|f| f.index)
            .collect();

        live.set_stage("Checking files");
        let opts = AddTorrentOptions {
            overwrite: true,
            only_files: only.clone(),
            output_folder: Some(out.to_string_lossy().into_owned()),
            ..Default::default()
        };
        let handle = match self
            .session
            .add_torrent(AddTorrent::from_bytes(info.torrent_bytes.clone()), Some(opts))
            .await?
        {
            AddTorrentResponse::Added(_, h) | AddTorrentResponse::AlreadyManaged(_, h) => h,
            AddTorrentResponse::ListOnly(_) => bail!("torrent engine returned only the file list"),
        };
        let id = handle.id();

        // Byte ranges of the picked files, to draw them like download segments.
        let mut ranges = Vec::new();
        let mut off = 0u64;
        let mut idx_all = 0usize;
        for f in handle
            .with_metadata(|m| m.file_infos.iter().map(|f| f.len).collect::<Vec<_>>())
            .unwrap_or_default()
        {
            if wanted.iter().any(|w| w.index == idx_all) {
                ranges.push((idx_all, off, off + f));
            }
            off += f;
            idx_all += 1;
        }

        // The pieces that hold the picked files.
        let piece = handle.with_metadata(|m| m.lengths().default_piece_length() as u64).unwrap_or(1).max(1);
        let mut picked: Vec<usize> =
            ranges.iter().filter(|r| r.2 > r.1).flat_map(|r| (r.1 / piece) as usize..=((r.2 - 1) / piece) as usize).collect();
        picked.dedup();
        let api = librqbit::Api::new(self.session.clone(), None);

        let mut done_wait = Box::pin(handle.wait_until_completed());
        let outcome: Result<()> = loop {
            tokio::select! {
                r = &mut done_wait => break r,
                _ = tokio::time::sleep(Duration::from_millis(500)) => {}
            }
            if live.cancelled() {
                break Err(Paused.into());
            }
            let st = handle.stats();
            if let Some(e) = &st.error {
                break Err(anyhow!("{e}"));
            }
            live.total.store(st.total_bytes, SeqCst);
            live.done.store(st.progress_bytes, SeqCst);
            let (speed, peers, seen) = match &st.live {
                Some(l) => (
                    l.download_speed.as_bytes(),
                    l.snapshot.peer_stats.live as usize,
                    l.snapshot.peer_stats.seen,
                ),
                None => (0, 0, 0),
            };
            live.speed.store(speed, SeqCst);
            live.conns.store(peers, SeqCst);
            live.set_stage(match (&st.live, peers) {
                (None, _) => "Checking files".to_string(),
                (Some(_), 0) => format!("Looking for peers ({seen} found)"),
                (Some(_), n) => format!("Downloading from {n} peers"),
            });
            *live.segs.lock().unwrap() = ranges
                .iter()
                .map(|&(i, s, e)| [s, e, s + st.file_progress.get(i).copied().unwrap_or(0)])
                .collect();
            if let Ok((have, _)) = api.api_dump_haves(id.into()) {
                *live.pieces.lock().unwrap() = fullness(&picked, |i| have.get(i).is_some_and(|b| *b));
            }
        };
        drop(done_wait);

        // Stop sharing once done or paused; files stay where they are.
        let _ = self.session.delete(id.into(), false).await;
        live.speed.store(0, SeqCst);
        live.conns.store(0, SeqCst);
        outcome?;
        // Files you didn't pick only hold scraps of pieces shared with the
        // picked ones: remove them so the folder shows what you asked for.
        if only.is_some() {
            for f in info.files.iter().filter(|f| !wanted.iter().any(|w| w.index == f.index) && !existed.contains(&f.index)) {
                let _ = std::fs::remove_file(out.join(Path::new(&f.path)));
            }
        }
        for f in &wanted {
            crate::safety::mark_from_internet(&out.join(Path::new(&f.path)), "");
        }
        live.done.store(live.total.load(SeqCst), SeqCst);
        Ok(result)
    }

    pub async fn stop(&self) {
        self.session.stop().await;
    }
}

/// Up to 40 equal stretches of the picked pieces, each in percent.
fn fullness(picked: &[usize], have: impl Fn(usize) -> bool) -> Vec<u8> {
    let parts = picked.len().min(40);
    (0..parts)
        .map(|n| {
            let part = &picked[n * picked.len() / parts..(n + 1) * picked.len() / parts];
            (part.iter().filter(|&&i| have(i)).count() * 100 / part.len()) as u8
        })
        .collect()
}

/// Name, files and layout of a torrent. Refuses file names that could leave
/// the download folder or misbehave on Windows (drive letters, device names,
/// alternate data streams), which the torrent library does not reject.
fn layout<B: AsRef<[u8]>>(info: &ValidatedTorrentMetaV1Info<B>, hash: &str) -> Result<(String, Vec<TorrentFile>, bool)> {
    let mut files = Vec::new();
    for (index, f) in info.iter_file_details().enumerate() {
        if f.attrs().padding {
            continue;
        }
        let parts: Vec<String> = f.filename.iter_components().map(|c| c.into_owned()).collect();
        if let Some(bad) = parts.iter().find(|p| !safe_component(p)) {
            bail!("this torrent has an unsafe file name ({bad:?}); not downloading it");
        }
        files.push(TorrentFile { index, path: parts.join("/"), size: f.len });
    }
    let name = info.name().map(|n| n.to_string()).or_else(|| files.first().map(|f| f.path.clone())).unwrap_or_else(|| hash.to_string());
    let multi = files.len() > 1 || files.first().is_some_and(|f| f.path.contains('/'));
    Ok((sanitize(&name), files, multi))
}

/// The files in a saved .torrent, with the numbers used to pick them.
pub fn file_list(torrent: &[u8]) -> Result<Vec<TorrentFile>> {
    let t = librqbit::torrent_from_bytes(torrent).context("not a .torrent file")?;
    let info = t.info.data.validate().context("damaged .torrent file")?;
    Ok(layout(&info, "torrent")?.1)
}

/// The files a saved .torrent writes, relative to the folder it was saved in
/// (`dir` for one file, `dir\<name>` for several): what deleting it may remove.
pub fn files_of(torrent: &[u8]) -> Result<(String, bool, Vec<PathBuf>)> {
    let t = librqbit::torrent_from_bytes(torrent).context("not a .torrent file")?;
    let info = t.info.data.validate().context("damaged .torrent file")?;
    let (name, files, multi) = layout(&info, "torrent")?;
    Ok((name, multi, files.into_iter().map(|f| f.path.split('/').collect::<PathBuf>()).collect()))
}

fn safe_component(c: &str) -> bool {
    !c.is_empty()
        && c != "."
        && c != ".."
        && !c.chars().any(|ch| matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || ch.is_control())
        // Only the two that turn letters around. Others appear in honest Arabic and Hebrew names.
        && !c.contains(['\u{202d}', '\u{202e}'])
        && !crate::safety::is_device_name(c)
        && matches!(Path::new(c).components().collect::<Vec<_>>()[..], [std::path::Component::Normal(_)])
}

/// magnet / http(s) link to a .torrent / local .torrent file / info hash.
async fn source(src: &str) -> Result<AddTorrent<'static>> {
    let s = src.trim();
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("magnet:") {
        return Ok(AddTorrent::from_url(s.to_string()));
    }
    if lower.starts_with("http://") || lower.starts_with("https://") {
        // Fetch it ourselves: browser identity, redirects, cookies-free.
        let client = crate::engine::make_client(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
            None,
        )?;
        let answer = client.get(s).send().await?.error_for_status()?;
        let bytes = crate::safety::read_limited(answer, crate::safety::MOST_TORRENT).await?;
        if bytes.first() != Some(&b'd') {
            bail!("that link didn't give a .torrent file");
        }
        return Ok(AddTorrent::from_bytes(bytes));
    }
    if s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(AddTorrent::from_url(format!("magnet:?xt=urn:btih:{s}")));
    }
    let bytes = std::fs::read(s).with_context(|| format!("couldn't read {s}"))?;
    Ok(AddTorrent::from_bytes(bytes))
}

fn sanitize(name: &str) -> String {
    let s: String = name
        .chars()
        .filter(|c| !crate::safety::changes_direction(*c))
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() { '_' } else { c })
        .collect();
    let s = s.trim().trim_end_matches('.').to_string();
    if s.is_empty() {
        "torrent".into()
    } else if !safe_component(&s) {
        format!("_{s}") // a device name such as "CON"
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spots_torrents() {
        assert!(is_torrent("magnet:?xt=urn:btih:abc"));
        assert!(is_torrent("https://x.org/a/ubuntu.iso.torrent"));
        assert!(is_torrent("https://x.org/a/ubuntu.iso.torrent?dl=1"));
        assert!(is_torrent("C:\\files\\x.torrent"));
        assert!(is_torrent("dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c"));
        assert!(!is_torrent("https://x.org/a.zip"));
    }

    #[test]
    fn cleans_names() {
        assert_eq!(sanitize("a:b/c?"), "a_b_c_");
        assert_eq!(sanitize("  ..  "), "torrent");
        assert_eq!(sanitize("CON"), "_CON");
    }

    #[test]
    fn refuses_names_that_leave_the_folder() {
        for bad in ["C:", "..", ".", "", "a\\b", "a/b", "file.txt:stream", "NUL", "com1.txt", "aux ", "x\u{1}", "com\u{b9}", "movie\u{202e}4pm.exe"] {
            assert!(!safe_component(bad), "{bad:?}");
        }
        for ok in ["ubuntu.iso", "Season 1", "con-tent.txt", "..hidden", "a.b.c"] {
            assert!(safe_component(ok), "{ok:?}");
        }
    }

    /// A minimal bencoded .torrent with the given file paths.
    fn torrent(paths: &[&[&str]]) -> Vec<u8> {
        fn s(x: &str) -> String {
            format!("{}:{x}", x.len())
        }
        let files: String = paths
            .iter()
            .map(|p| format!("d6:lengthi1e4:pathl{}ee", p.iter().map(|c| s(c)).collect::<String>()))
            .collect();
        let pieces = "x".repeat(20);
        format!("d4:infod5:filesl{files}e4:name{}12:piece lengthi16384e6:pieces20:{pieces}ee", s("pack")).into_bytes()
    }

    #[test]
    fn lists_files_of_a_saved_torrent() {
        let (name, multi, files) = files_of(&torrent(&[&["a.txt"], &["sub", "b.txt"]])).unwrap();
        assert_eq!((name.as_str(), multi), ("pack", true));
        assert_eq!(files, [PathBuf::from("a.txt"), Path::new("sub").join("b.txt")]);
        let evil = torrent(&[&["C:", "Windows", "evil.dll"], &["ok"]]);
        // The library itself accepts it: the check here is what stops it.
        assert!(librqbit::torrent_from_bytes(&evil).unwrap().info.data.validate().is_ok());
        assert!(files_of(&evil).is_err(), "drive letter accepted");
        assert!(files_of(&torrent(&[&["x.txt:stream"], &["ok"]])).is_err());
        assert!(files_of(b"not a torrent").is_err());
    }
}
