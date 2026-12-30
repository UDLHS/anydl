//! Videos that a site sends as many small files (HLS and DASH). The pieces
//! are fetched side by side and written one after another into one file, which
//! the app then turns into an MP4.

use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, KeyIvInit};
use anydl::{
    auth::{self, Credentials},
    engine::{Global, Live, Paused},
};
use anyhow::{bail, Context, Result};
use futures_util::{stream, StreamExt};
use reqwest::{
    header::{HeaderMap, RANGE},
    Client, StatusCode,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    io::{Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst},
        Arc,
    },
    time::Duration,
};
use tokio::sync::Mutex;
use url::Url;

/// Pieces wait in memory for the ones before them, and a pause loses the
/// unfinished ones, so not too many.
const MOST_AT_ONCE: usize = 4;
const TRIES: u32 = 6;
/// Far more than any real piece or playlist.
const BIGGEST: usize = 256 << 20;
const BIGGEST_LIST: usize = 32 << 20;

/// Where the pieces of a stream are.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pieces {
    /// The link is an HLS playlist. It is read again at every start, because
    /// it may hand out links that expire.
    Playlist,
    /// The links, relative to the part's own.
    List(Vec<String>),
}

#[derive(Clone, Debug, PartialEq)]
struct Key {
    link: Url,
    iv: [u8; 16],
}

#[derive(Clone, Debug, PartialEq)]
struct Piece {
    link: Url,
    /// First byte and length, when it is a stretch of a bigger file.
    range: Option<(u64, u64)>,
    key: Option<Key>,
    /// Seconds. 0 for the header that MP4 pieces need before them.
    length: f64,
}

/// What is on disk already, so a pause or a crash costs a few pieces at most.
#[derive(Serialize, Deserialize)]
struct Saved {
    stream: u64,
    count: usize,
    bytes: u64,
    #[serde(default)]
    counters: Counters,
}

pub struct Source<'a> {
    pub link: &'a Url,
    pub pieces: &'a Pieces,
    pub headers: HeaderMap,
    pub credentials: Credentials,
    pub agent: &'a str,
    /// The size yt-dlp expects, for the progress until we know better.
    pub size: u64,
    pub at_once: usize,
}

struct Fetcher<'a> {
    client: Client,
    source: &'a Source<'a>,
    global: &'a Global,
    live: &'a Live,
    /// Bytes that arrived, including those of unfinished pieces.
    got: AtomicU64,
    /// Bytes that a pause can't lose.
    kept: AtomicU64,
    busy: AtomicUsize,
    keys: Mutex<HashMap<Url, [u8; 16]>>,
}

pub async fn download(source: &Source<'_>, file: &Path, global: &Global, live: &Arc<Live>) -> Result<PathBuf> {
    let client = Client::builder()
        .user_agent(source.agent)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30));
    let fetcher = Fetcher {
        client: auth::with_cookies(client, &source.credentials).build()?,
        source,
        global,
        live,
        got: AtomicU64::new(0),
        kept: AtomicU64::new(0),
        busy: AtomicUsize::new(0),
        keys: Default::default(),
    };
    let result = tokio::select! {
        r = fetcher.run(file) => r,
        _ = crate::jobs::cancelled(live) => Err(Paused.into()),
    };
    let kept = fetcher.kept.load(SeqCst);
    live.done.store(kept, SeqCst);
    *live.segs.lock().unwrap() = vec![[0, live.total.load(SeqCst), kept]];
    result.map(|_| file.into())
}

impl Fetcher<'_> {
    async fn run(&self, file: &Path) -> Result<()> {
        let pieces = match &self.source.pieces {
            Pieces::Playlist => {
                let (list, at) = self.playlist().await?;
                parse(&list, &at)?
            }
            Pieces::List(links) => links
                .iter()
                .map(|l| Ok(Piece { link: self.source.link.join(l)?, range: None, key: None, length: 1.0 }))
                .collect::<Result<_>>()
                .context("bad media link")?,
        };
        if pieces.is_empty() {
            bail!("the site sent an empty video");
        }
        let total: f64 = pieces.iter().map(|p| p.length).sum();

        std::fs::create_dir_all(file.parent().context("no folder")?)?;
        let notes = file.with_extension("json");
        let stream = fingerprint(&pieces);
        let mut out = std::fs::OpenOptions::new().create(true).write(true).truncate(false).open(file)?;
        let mut saved = std::fs::read(&notes)
            .ok()
            .and_then(|b| serde_json::from_slice::<Saved>(&b).ok())
            .filter(|s| s.stream == stream && s.count <= pieces.len() && out.metadata().is_ok_and(|m| m.len() >= s.bytes))
            .unwrap_or(Saved { stream, count: 0, bytes: 0, counters: Counters::default() });
        out.set_len(saved.bytes)?;
        out.seek(SeekFrom::Start(saved.bytes))?;
        self.got.store(saved.bytes, SeqCst);
        self.kept.store(saved.bytes, SeqCst);
        let mut seconds: f64 = pieces[..saved.count].iter().map(|p| p.length).sum();

        let write = async {
            let rest = pieces[saved.count..].to_vec();
            let mut arriving = stream::iter(rest)
                .map(|piece| async move {
                    let bytes = self.piece(&piece).await?;
                    anyhow::Ok((piece, bytes))
                })
                .buffered(self.source.at_once.clamp(1, MOST_AT_ONCE));
            while let Some(next) = arriving.next().await {
                let (piece, mut bytes) = next?;
                saved.counters.join(&mut bytes);
                saved.count += 1;
                saved.bytes += bytes.len() as u64;
                seconds += piece.length;
                // Phone storage can stall for seconds, so not on a network thread.
                out = tokio::task::spawn_blocking(move || out.write_all(&bytes).map(|_| out)).await??;
                // The note must never promise more than the file holds.
                out = {
                    let (note, path) = (serde_json::to_vec(&saved)?, notes.clone());
                    tokio::task::spawn_blocking(move || {
                        out.sync_data()?;
                        std::fs::write(path, note).map(|_| out)
                    })
                    .await??
                };
                self.kept.store(saved.bytes, SeqCst);
                // Nobody knows the size before the end, but it soon gets close.
                let guess = if seconds >= total {
                    saved.bytes
                } else if seconds > total / 50.0 || self.source.size == 0 {
                    (saved.bytes as f64 * total / seconds.max(1.0)) as u64
                } else {
                    self.source.size
                };
                self.live.total.store(guess.max(saved.bytes), SeqCst);
            }
            anyhow::Ok(())
        };
        tokio::select! {
            r = write => r?,
            _ = self.watch() => unreachable!(),
        }
        self.live.speed.store(0, SeqCst);
        self.live.conns.store(0, SeqCst);
        let _ = std::fs::remove_file(notes);
        Ok(())
    }

    /// Keeps the numbers on the screen moving.
    async fn watch(&self) {
        let (mut before, mut speed) = (self.got.load(SeqCst), 0.0);
        self.live.total.store(self.source.size.max(before), SeqCst);
        loop {
            let got = self.got.load(SeqCst);
            speed = speed * 0.7 + got.saturating_sub(before) as f64 * 2.0 * 0.3;
            before = got;
            let total = self.live.total.load(SeqCst);
            // What is on its way counts, but only finishing makes it full.
            let done = got.min(total);
            self.live.done.store(done, SeqCst);
            self.live.speed.store(speed as u64, SeqCst);
            self.live.conns.store(self.busy.load(SeqCst), SeqCst);
            *self.live.segs.lock().unwrap() = vec![[0, total, done]];
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    /// The playlist's text and its final address, which its links start from.
    async fn playlist(&self) -> Result<(String, Url)> {
        let (bytes, at) = self.patiently(self.source.link, None, BIGGEST_LIST, false).await?;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if !text.trim_start_matches('\u{feff}').trim_start().starts_with("#EXTM3U") {
            bail!("the video link no longer works; share the video again");
        }
        Ok((text, at))
    }

    async fn piece(&self, piece: &Piece) -> Result<Vec<u8>> {
        let (bytes, _) = self.patiently(&piece.link, piece.range, BIGGEST, true).await?;
        let Some(key) = &piece.key else { return Ok(bytes) };
        let secret = {
            // Locked while asking, so the same key isn't fetched many times.
            let mut keys = self.keys.lock().await;
            match keys.get(&key.link) {
                Some(k) => *k,
                None => {
                    let (k, _) = self.patiently(&key.link, None, 4096, false).await?;
                    let k: [u8; 16] = k.try_into().ok().context("the site sent a wrong key for this video")?;
                    keys.insert(key.link.clone(), k);
                    k
                }
            }
        };
        cbc::Decryptor::<aes::Aes128>::new(&secret.into(), &key.iv.into())
            .decrypt_padded_vec_mut::<Pkcs7>(&bytes)
            .ok()
            .context("a piece of the video is damaged")
    }

    async fn patiently(&self, link: &Url, range: Option<(u64, u64)>, most: usize, counts: bool) -> Result<(Vec<u8>, Url)> {
        let mut wait = Duration::from_millis(500);
        for attempt in 1.. {
            let _turn = self.global.conns.acquire().await?;
            self.busy.fetch_add(1, SeqCst);
            let got = AtomicU64::new(0);
            let result = self.fetch(link, range, most, counts.then_some(&got)).await;
            self.busy.fetch_sub(1, SeqCst);
            match result {
                Ok(done) => return Ok(done),
                Err((again, e)) => {
                    self.got.fetch_sub(got.load(SeqCst), SeqCst);
                    if !again || attempt == TRIES {
                        return Err(e);
                    }
                }
            }
            drop(_turn);
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(Duration::from_secs(8));
        }
        unreachable!()
    }

    /// The error says whether trying again may help.
    async fn fetch(
        &self, link: &Url, range: Option<(u64, u64)>, most: usize, got: Option<&AtomicU64>,
    ) -> Result<(Vec<u8>, Url), (bool, anyhow::Error)> {
        let source = self.source;
        let mut headers = auth::plain_for(&source.headers, link);
        headers.extend(source.credentials.bound_for(source.link, link, true));
        if let Some((start, length)) = range {
            headers.insert(RANGE, format!("bytes={start}-{}", start + length - 1).parse().unwrap());
        }
        let mut answer = self.client.get(link.clone()).headers(headers).send().await.map_err(|e| (true, e.into()))?;
        let status = answer.status();
        if !status.is_success() {
            let busy = status.is_server_error() || matches!(status, StatusCode::TOO_MANY_REQUESTS | StatusCode::REQUEST_TIMEOUT);
            let e = if matches!(status, StatusCode::FORBIDDEN | StatusCode::GONE | StatusCode::NOT_FOUND) {
                anyhow::anyhow!("the video link no longer works; share the video again")
            } else {
                anyhow::anyhow!("the site answered {status}")
            };
            return Err((busy, e));
        }
        let at = answer.url().clone();
        let expected = answer.content_length();
        let mut bytes = Vec::with_capacity(expected.unwrap_or(0).min(16 << 20) as usize);
        while let Some(chunk) = answer.chunk().await.map_err(|e| (true, e.into()))? {
            if let Some(l) = &self.global.limiter {
                l.take(chunk.len()).await;
            }
            if let Some(got) = got {
                got.fetch_add(chunk.len() as u64, SeqCst);
                self.got.fetch_add(chunk.len() as u64, SeqCst);
            }
            bytes.extend_from_slice(&chunk);
            if bytes.len() > most {
                return Err((false, anyhow::anyhow!("the site sent something else than this video")));
            }
        }
        // A server that ignores the range sends the whole file.
        if let (Some((start, length)), StatusCode::OK) = (range, status) {
            let (start, end) = (start as usize, (start + length) as usize);
            if bytes.len() < end {
                return Err((true, anyhow::anyhow!("a piece of the video is too short")));
            }
            bytes = bytes[start..end].to_vec();
        }
        if range.is_some_and(|(_, length)| bytes.len() as u64 != length) {
            return Err((true, anyhow::anyhow!("a piece of the video is too short")));
        }
        Ok((bytes, at))
    }
}

/// The last packet number of every track in an MPEG transport stream.
type Numbers = HashMap<u16, u8>;

/// TS packets of a track are numbered, and every piece starts anew. A reader
/// takes such a gap for lost data and drops the picture before it, so the
/// numbers are made to go on. Other formats are left alone.
#[derive(Default, Serialize, Deserialize)]
struct Counters(Numbers);

impl Counters {
    fn join(&mut self, piece: &mut [u8]) {
        const PACKET: usize = 188;
        if piece.is_empty() || !piece.len().is_multiple_of(PACKET) || piece.chunks(PACKET).any(|p| p[0] != 0x47) {
            return;
        }
        let mut shifts: Numbers = HashMap::new();
        for packet in piece.chunks_mut(PACKET) {
            let track = u16::from_be_bytes([packet[1], packet[2]]) & 0x1fff;
            // Filling, which has no numbers.
            if track == 0x1fff {
                continue;
            }
            let number = packet[3] & 0x0f;
            // Packets without content repeat the number before them.
            let step = (packet[3] >> 4) & 1;
            let shift = *shifts.entry(track).or_insert_with(|| match self.0.get(&track) {
                Some(last) => last.wrapping_add(step).wrapping_sub(number) & 0x0f,
                None => 0,
            });
            let number = (number + shift) & 0x0f;
            packet[3] = packet[3] & 0xf0 | number;
            self.0.insert(track, number);
        }
    }
}

/// The same video again? Links may carry a new key each time, so they don't count.
fn fingerprint(pieces: &[Piece]) -> u64 {
    let mut h = DefaultHasher::new();
    for p in pieces {
        (p.length.to_bits(), p.range, p.key.is_some()).hash(&mut h);
    }
    h.finish()
}

/// Reads an HLS playlist (RFC 8216) of one stream.
fn parse(text: &str, at: &Url) -> Result<Vec<Piece>> {
    let mut pieces = vec![];
    let mut number: u64 = 0;
    let mut length = 0.0;
    let mut range: Option<(u64, Option<u64>)> = None;
    // Where the last range ended, for ranges that don't say where they start.
    let mut last_end: HashMap<Url, u64> = HashMap::new();
    // A key without its own start value uses the piece's number.
    let mut key: Option<(Url, Option<[u8; 16]>)> = None;
    let mut ended = false;
    let keyed = |key: &Option<(Url, Option<[u8; 16]>)>, number: u64| {
        key.as_ref().map(|(link, iv)| Key { link: link.clone(), iv: iv.unwrap_or(u128::from(number).to_be_bytes()) })
    };
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(v) = line.strip_prefix("#EXTINF:") {
            length = v.split(',').next().unwrap_or("").trim().parse::<f64>().ok().filter(|l| l.is_finite() && *l > 0.0).unwrap_or(0.0);
        } else if let Some(v) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            number = v.trim().parse().unwrap_or(0);
        } else if let Some(v) = line.strip_prefix("#EXT-X-BYTERANGE:") {
            range = Some(byte_range(v)?);
        } else if let Some(v) = line.strip_prefix("#EXT-X-KEY:") {
            let a = attributes(v);
            let get = |k: &str| a.get(k).map(String::as_str);
            key = match get("METHOD") {
                Some("NONE") => None,
                Some("AES-128") if matches!(get("KEYFORMAT"), None | Some("identity")) => {
                    let link = at.join(get("URI").context("the video has no key")?)?;
                    if !matches!(link.scheme(), "http" | "https") {
                        bail!("This video is copy-protected, and anydl doesn't break that.");
                    }
                    let iv = get("IV").map(start_value).transpose()?;
                    Some((link, iv))
                }
                _ => bail!("This video is copy-protected, and anydl doesn't break that."),
            };
        } else if let Some(v) = line.strip_prefix("#EXT-X-MAP:") {
            let a = attributes(v);
            let link = at.join(a.get("URI").context("bad playlist")?)?;
            let range = a.get("BYTERANGE").map(|r| byte_range(r)).transpose()?.map(|(n, start)| (start.unwrap_or(0), n));
            pieces.push(Piece { link, range, key: keyed(&key, number), length: 0.0 });
        } else if line == "#EXT-X-ENDLIST" {
            ended = true;
        } else if line.starts_with("#EXT-X-STREAM-INF") {
            bail!("the site sent a list of qualities instead of the video");
        } else if !line.starts_with('#') {
            let link = at.join(line).context("bad media link")?;
            let range = match range.take() {
                Some((n, start)) => {
                    let start = start.unwrap_or_else(|| last_end.get(&link).copied().unwrap_or(0));
                    last_end.insert(link.clone(), start.checked_add(n).context("bad playlist")?);
                    Some((start, n))
                }
                None => None,
            };
            pieces.push(Piece { link, range, key: keyed(&key, number), length });
            number += 1;
            length = 0.0;
        }
    }
    if !ended {
        bail!("This is a live stream. anydl can download it when it has ended.");
    }
    Ok(pieces)
}

/// "length[@start]"
fn byte_range(text: &str) -> Result<(u64, Option<u64>)> {
    let (n, start) = match text.trim().split_once('@') {
        Some((n, start)) => (n, Some(start.trim().parse().context("bad playlist")?)),
        None => (text.trim(), None),
    };
    let n: u64 = n.trim().parse().context("bad playlist")?;
    if n == 0 || n > BIGGEST as u64 || start.is_some_and(|s: u64| s.checked_add(n).is_none()) {
        bail!("bad playlist");
    }
    Ok((n, start))
}

fn start_value(text: &str) -> Result<[u8; 16]> {
    let hex = text.trim_start_matches("0x").trim_start_matches("0X");
    Ok(u128::from_str_radix(hex, 16).context("bad playlist")?.to_be_bytes())
}

/// `KEY=value,KEY="value, with a comma"`
fn attributes(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut rest = text;
    while let Some((name, after)) = rest.split_once('=') {
        let (value, next) = match after.strip_prefix('"') {
            Some(quoted) => {
                let (value, next) = quoted.split_once('"').unwrap_or((quoted, ""));
                (value, next.trim_start().strip_prefix(',').unwrap_or(""))
            }
            None => after.split_once(',').unwrap_or((after, "")),
        };
        out.insert(name.trim().to_string(), value.trim().to_string());
        rest = next;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at() -> Url {
        Url::parse("https://cdn.example.org/v/list.m3u8?t=1").unwrap()
    }

    #[test]
    fn playlists_are_read() {
        let list = "#EXTM3U\r\n#EXT-X-MEDIA-SEQUENCE:7\n#EXT-X-MAP:URI=\"init.mp4\",BYTERANGE=\"100@0\"\n\
            #EXTINF:4.5,a title\n#EXT-X-BYTERANGE:50@100\nall.mp4\n#EXTINF:4,\n#EXT-X-BYTERANGE:60\nall.mp4\n\
            #EXT-X-KEY:METHOD=AES-128,URI=\"/key?a=1,2\"\n#EXTINF:3,\nhttps://other.example.org/c.ts\n\
            #EXT-X-KEY:METHOD=AES-128,URI=\"k\",IV=0x0A\n#EXTINF:3,\nd.ts\n#EXT-X-KEY:METHOD=NONE\n#EXTINF:1,\ne.ts\n#EXT-X-ENDLIST\n";
        let p = parse(list, &at()).unwrap();
        let links: Vec<&str> = p.iter().map(|p| p.link.as_str()).collect();
        assert_eq!(links[0], "https://cdn.example.org/v/init.mp4");
        assert_eq!(links[3], "https://other.example.org/c.ts");
        assert_eq!(p.iter().map(|p| p.range).collect::<Vec<_>>()[..4], [Some((0, 100)), Some((100, 50)), Some((150, 60)), None]);
        // The third piece of a list that starts at 7.
        let key = p[3].key.clone().unwrap();
        assert_eq!((key.link.as_str(), u128::from_be_bytes(key.iv)), ("https://cdn.example.org/key?a=1,2", 9));
        assert_eq!(u128::from_be_bytes(p[4].key.clone().unwrap().iv), 10);
        assert_eq!((p[5].key.clone(), p[0].length, p[1].length), (None, 0.0, 4.5));
    }

    #[test]
    fn packet_numbers_go_on_in_the_next_piece() {
        let piece = |numbers: &[(u16, u8, u8)]| -> Vec<u8> {
            numbers.iter().flat_map(|&(track, content, n)| {
                let mut p = vec![7u8; 188];
                p[..4].copy_from_slice(&[0x47, 0x40 | (track >> 8) as u8, track as u8, content << 4 | n]);
                p
            }).collect()
        };
        let mut c = Counters::default();
        let mut first = piece(&[(256, 1, 0), (257, 1, 14), (256, 1, 1), (257, 3, 15)]);
        let same = first.clone();
        c.join(&mut first);
        assert_eq!(first, same);
        // As after a restart of the app.
        let mut c: Counters = serde_json::from_slice(&serde_json::to_vec(&c).unwrap()).unwrap();
        let mut second = piece(&[(256, 1, 0), (256, 2, 0), (256, 1, 1), (257, 1, 5), (0x1fff, 1, 3)]);
        c.join(&mut second);
        assert_eq!(second, piece(&[(256, 1, 2), (256, 2, 2), (256, 1, 3), (257, 1, 0), (0x1fff, 1, 3)]));
        let mut other = b"ftyp".repeat(47);
        c.join(&mut other);
        assert_eq!(other, b"ftyp".repeat(47));
    }

    #[test]
    fn protected_and_live_streams_are_refused() {
        let why = |list: &str| parse(list, &at()).unwrap_err().to_string();
        assert!(why("#EXTM3U\n#EXTINF:1,\na.ts\n").contains("live"));
        for key in ["METHOD=SAMPLE-AES,URI=\"skd://x\"", "METHOD=AES-128,URI=\"k\",KEYFORMAT=\"com.apple.streamingkeydelivery\"", "METHOD=AES-128,URI=\"skd://x\""] {
            assert!(why(&format!("#EXTM3U\n#EXT-X-KEY:{key}\n#EXTINF:1,\na.ts\n#EXT-X-ENDLIST")).contains("copy-protected"));
        }
        assert!(why("#EXTM3U\n#EXTINF:1,\n#EXT-X-BYTERANGE:0@1\na.ts\n#EXT-X-ENDLIST").contains("bad playlist"));
        // The second stretch starts where the first ended, and would end past the largest number.
        let far = format!("#EXTM3U\n#EXT-X-BYTERANGE:9@{}\na.ts\n#EXT-X-BYTERANGE:9\na.ts\n#EXT-X-ENDLIST", u64::MAX - 9);
        assert!(why(&far).contains("bad playlist"));
    }
}
