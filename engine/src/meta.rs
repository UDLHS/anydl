//! Resume sidecar file (`<name>.anydl`): which byte ranges are done.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Seg {
    pub start: u64,
    /// Exclusive. Can shrink while downloading when the segment is split.
    pub end: u64,
    /// Next byte to write. Only advanced after the bytes are written to disk.
    pub pos: u64,
    #[serde(skip)]
    pub busy: bool,
    /// Bytes received so far (written + buffered), absolute. Splits never cut below this.
    #[serde(skip)]
    pub recv: u64,
    /// Recent speed of the connection working on this range (bytes/s).
    #[serde(skip)]
    pub rate: f64,
    #[serde(skip)]
    pub last_recv: u64,
    /// End of the request currently in flight. Splits never cut below this,
    /// so a connection is never dropped mid-response (it stays reusable).
    #[serde(skip)]
    pub req_end: u64,
}

impl Seg {
    pub fn new(start: u64, end: u64) -> Seg {
        Seg { start, end, pos: start, busy: false, recv: start, rate: 0.0, last_recv: start, req_end: start }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Meta {
    pub url: String,
    #[serde(default)]
    pub origin: Option<String>,
    #[serde(default)]
    pub sha256: Option<String>,
    pub total: u64,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub segs: Vec<Seg>,
}

impl Meta {
    pub fn load(path: &Path) -> Option<Meta> {
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    }

    /// Write to a temp file then rename, so a crash never leaves a half-written meta.
    pub fn save(&self, path: &Path) -> Result<()> {
        use std::io::Write;
        let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
        tmp.write_all(&serde_json::to_vec(self)?)?;
        tmp.as_file().sync_all()?;
        tmp.persist(path)?;
        Ok(())
    }

    /// Is this sidecar's partial file the same resource the server has now?
    ///
    /// Identity is the link the user gave (`origin`) plus a strong validator.
    /// The final URL is not compared: signed CDN links (GitHub, S3) change
    /// once they expire while the file behind them stays the same, and the
    /// strong ETag / Last-Modified plus `If-Range` on every request already
    /// prove the bytes come from the same version.
    pub fn matches(&self, info: &crate::probe::ProbeInfo, total: u64) -> bool {
        if self.total != total
            || total == 0
            || self.origin.as_deref().unwrap_or(&self.url) != info.origin.as_str()
            || !info.ranges
            || info.validator().is_none()
            || self.etag != info.etag
            || self.last_modified != info.last_modified
            || self.sha256.as_ref().is_some_and(|h| h.len() != 64 || !h.bytes().all(|x| x.is_ascii_hexdigit()))
        {
            return false;
        }
        // Splitting appends segments out of order. Require one exact partition.
        let mut ranges: Vec<_> = self.segs.iter().collect();
        ranges.sort_unstable_by_key(|s| s.start);
        let mut next = 0;
        for s in ranges {
            if s.start != next || s.start >= s.end || !(s.start..=s.end).contains(&s.pos) {
                return false;
            }
            next = s.end;
        }
        next == total
    }
}
