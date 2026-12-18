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
        let tmp = path.with_extension("anydl-tmp");
        std::fs::write(&tmp, serde_json::to_vec(self)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    /// Is the file on the server still the same one we started downloading?
    pub fn matches(&self, total: u64, etag: Option<&str>, last_modified: Option<&str>) -> bool {
        if self.total != total {
            return false;
        }
        match (self.etag.as_deref(), etag) {
            (Some(a), Some(b)) => return a == b,
            _ => {}
        }
        match (self.last_modified.as_deref(), last_modified) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        }
    }
}
