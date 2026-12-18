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
    /// The download this partial belongs to (the app's job id). Another
    /// download never reuses or deletes it. None in older sidecars.
    #[serde(default)]
    pub owner: Option<String>,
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
    /// Validators only identify versions *of one resource* (RFC 9110 8.8.3),
    /// so the resource itself must match too: the same link the user gave
    /// (`origin`) and the same final URL. See [`same_resource`] for the one
    /// relaxation (refreshed signatures), which needs a strong ETag.
    pub fn matches(&self, info: &crate::probe::ProbeInfo, total: u64) -> bool {
        let strong_etag = info.validator().is_some_and(|v| v.starts_with('"'));
        if self.total != total
            || total == 0
            || self.origin.as_deref().unwrap_or(&self.url) != info.origin.as_str()
            || !same_resource(&self.url, &info.final_url, strong_etag)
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

/// Query parameters that only sign or time-limit a link. Two links that
/// differ only in these name the same stored object:
/// AWS SigV2/V4, Google Cloud Storage, Azure SAS, CloudFront and GitHub.
const SIGNATURE_PARAMS: [&str; 39] = [
    // AWS S3 (SigV4 and SigV2)
    "x-amz-algorithm", "x-amz-credential", "x-amz-date", "x-amz-expires", "x-amz-signedheaders", "x-amz-signature",
    "x-amz-security-token", "awsaccesskeyid", "signature", "expires",
    // Google Cloud Storage
    "x-goog-algorithm", "x-goog-credential", "x-goog-date", "x-goog-expires", "x-goog-signedheaders",
    "x-goog-signature", "googleaccessid",
    // Azure blob SAS (GitHub release assets use these)
    "sv", "ss", "srt", "sp", "se", "st", "spr", "sig", "si", "sr", "skoid", "sktid", "skt", "ske", "sks", "skv",
    "sdd", "ses",
    // CloudFront
    "key-pair-id", "policy",
    // GitHub
    "jwt", "token",
];

/// Do two final URLs name the same resource? Identical URLs do. With a
/// strong ETag, links that differ *only* in signing parameters do too:
/// scheme, host, port, path and every other query parameter must be equal.
/// Last-Modified alone is not trusted for this (one-second resolution, and
/// unrelated objects often share it).
pub fn same_resource(saved: &str, now: &url::Url, strong_etag: bool) -> bool {
    if saved == now.as_str() {
        return true;
    }
    let Ok(saved) = url::Url::parse(saved) else { return false };
    let unsigned = |u: &url::Url| {
        let mut q: Vec<(String, String)> = u
            .query_pairs()
            .filter(|(k, _)| !SIGNATURE_PARAMS.contains(&k.to_ascii_lowercase().as_str()))
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        q.sort();
        q
    };
    strong_etag
        && saved.scheme() == now.scheme()
        && saved.host_str().map(str::to_ascii_lowercase) == now.host_str().map(str::to_ascii_lowercase)
        && saved.port_or_known_default() == now.port_or_known_default()
        && saved.path() == now.path()
        && unsigned(&saved) == unsigned(now)
}

#[cfg(test)]
mod tests {
    use super::same_resource;
    use url::Url;

    #[test]
    fn only_signatures_may_differ() {
        let u = |s: &str| Url::parse(s).unwrap();
        let gh = "https://release-assets.githubusercontent.com/github-production-release-asset/1/abc";
        assert!(same_resource(&format!("{gh}?sp=r&se=1&sig=old&jwt=a"), &u(&format!("{gh}?sp=r&se=2&sig=new&jwt=b")), true));
        assert!(same_resource(
            "https://b.s3.amazonaws.com/k.zip?X-Amz-Date=1&X-Amz-Signature=a",
            &u("https://b.s3.amazonaws.com/k.zip?X-Amz-Signature=b&X-Amz-Date=2"),
            true
        ));
        // Not with Last-Modified alone.
        assert!(!same_resource(&format!("{gh}?sig=old"), &u(&format!("{gh}?sig=new")), false));
        // Any other difference is another resource.
        assert!(!same_resource("https://h/a?id=1&sig=x", &u("https://h/a?id=2&sig=x"), true));
        assert!(!same_resource("https://h/a?sig=x", &u("https://h/b?sig=y"), true));
        assert!(!same_resource("https://h/a?sig=x", &u("https://cdn.h/a?sig=y"), true));
        assert!(!same_resource("https://h/a?sig=x", &u("https://h:8443/a?sig=y"), true));
        assert!(!same_resource("https://h/a?sig=x", &u("http://h/a?sig=y"), true));
        assert!(same_resource("https://h/a", &u("https://h/a"), false));
    }
}
