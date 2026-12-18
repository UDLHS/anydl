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
    SessionOptions,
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
    pub async fn new(state_dir: &Path, default_out: &Path) -> Result<Self> {
        std::fs::create_dir_all(state_dir).ok();
        let mk = |port: u16| SessionOptions {
            listen: Some(ListenerOptions {
                mode: ListenerMode::TcpAndUtp,
                listen_addr: SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)),
                enable_upnp_port_forwarding: true,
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
        let info = &r.info;
        let files: Vec<TorrentFile> = info
            .iter_file_details()
            .enumerate()
            .filter(|(_, f)| !f.attrs().padding)
            .map(|(index, f)| TorrentFile {
                index,
                path: f.filename.to_vec().join("/"),
                size: f.len,
            })
            .collect();
        let name = info
            .name()
            .map(|n| n.to_string())
            .or_else(|| files.first().map(|f| f.path.clone()))
            .unwrap_or_else(|| r.info_hash.as_string());
        Ok(TorrentInfo {
            total: files.iter().map(|f| f.size).sum(),
            multi: files.len() > 1 || files.first().is_some_and(|f| f.path.contains('/')),
            name: sanitize(&name),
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
        live.done.store(live.total.load(SeqCst), SeqCst);
        Ok(result)
    }

    pub async fn stop(&self) {
        self.session.stop().await;
    }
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
        let bytes = client.get(s).send().await?.error_for_status()?.bytes().await?;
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
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() { '_' } else { c })
        .collect();
    let s = s.trim().trim_end_matches('.').to_string();
    if s.is_empty() { "torrent".into() } else { s }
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
    }
}
