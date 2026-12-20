# Any-Downloader — Research & Design Notes

_Last updated: 2026-12-16_

Goal: an IDM-style download manager for Windows that is **faster than IDM**, catches downloads from **any site** (direct files, video, audio, software, HLS/DASH streams), and handles **playlists, channels and profiles** (YouTube, Instagram, Facebook, X/Twitter, TikTok, etc.).

---

## 1. How IDM actually works (and where it's weak)

| IDM feature | How it works | Weakness we can beat |
|---|---|---|
| **Dynamic segmentation** | Doesn't split the file once up front. When a connection frees up, it finds the **largest remaining segment and splits it in half**, giving the new half to that connection. | Fixed max connection count (default 8, max 32), chosen by the user rather than measured. |
| **Connection reuse** | A connection that finishes its segment is kept alive and given new work, so it skips a new TCP/TLS handshake. If a segment's connection hasn't started yet, a finished connection "steals" it. | HTTP/1.1 only. No HTTP/3/QUIC. |
| **Crash-safe resume** | Saves segment positions several times a minute. | Writes parts to a temp folder, then **assembles them into the final file at the end**. On a 50 GB file that's a long extra copy. |
| **Browser integration** | Browser extension and native host spot media and download requests and show the "Download this video" panel. | Grabs only one stream URL. Fails on sites that need signature or JS solving (YouTube), and has no real playlist/channel support. |
| **Refresh download address** | When a signed URL expires, the user re-opens the page to get a fresh link. | Manual. We can re-extract automatically. |

Source: IDM's own docs ([segmentation](https://cn.internetdownloadmanager.com/support/segmentation.html), [features](https://www.internetdownloadmanager.com/features.html)). The "up to 8× faster" figure is IDM's own marketing claim, not an independent measurement.

**What actually makes multi-connection faster:**
1. Many servers and CDNs **limit speed per connection**, not per user. N connections give roughly N× until your line is full.
2. A single TCP stream on a long or lossy path can't fill the pipe: one lost packet halves its window. Several streams hide this.
3. Multiple connections can reach **different CDN edge IPs**.
4. This only helps if the server sends `Accept-Ranges: bytes`. Otherwise you fall back to one stream.

Typical real gain on cooperative servers is **3–5×** over a single connection ([systutorials](https://www.systutorials.com/multi-connection-multi-part-file-downloading-tools-on-linux/), [tecmint](https://www.tecmint.com/commandline-download-accelerators-for-linux/)).

---

## 2. The speed engine — how to beat IDM

### 2.1 Segmentation (core algorithm)
- **IDM-style work stealing:** keep a set of `[start, end)` ranges. When a worker finishes, split the largest remaining range at its midpoint, but **only if the remainder is at least ~1–2 MB**. Otherwise let the slow worker finish, or start a duplicate race (below).
- **Adaptive connection count (the big win over IDM):** start with 4 connections. Add one every ~1 s while total throughput rises by more than 5%. Stop or back off when it plateaus, or on `429` / `503` / connection resets. Remember the best count **per host** in a small DB.
- **Tail racing ("endgame mode"):** for the last 1–2 segments, if one connection is far slower than the average, start a second request for the same tail and take whichever finishes first. This removes the slow-last-percent problem.
- **Per-connection speed stats:** drop and replace a connection that runs below 20% of the median for more than 5 s. It's often a bad CDN node.

### 2.2 Network layer
- **Connection pooling + keep-alive**, as IDM does.
- **TLS session resumption and 0-RTT** for new connections to the same host.
- **Multi-IP spreading:** resolve every A/AAAA record for the host, plus several DoH resolvers, and spread connections across edge IPs. Then the per-connection or per-edge limit isn't a single bottleneck.
- **HTTP/2:** multiplexed streams share one TCP congestion window. That's good for many small HLS fragments, but **worse** than separate TCP connections for one big file on a lossy link. Use H2 for fragments and multiple H1/H2 connections for big ranges.
- **HTTP/3 (QUIC):** no head-of-line blocking, faster handshake, survives network changes. Use it when the server advertises `Alt-Svc: h3` (Cloudflare, Google, Meta CDNs).
- **Large socket receive buffers** (4–8 MB SO_RCVBUF) so high-bandwidth, high-latency links aren't capped by the window.
- **Mirror / multi-source:** if the same file exists on several URLs (SourceForge mirrors, Metalink, GitHub release plus CDN), pull different ranges from each source at once. Verify with size plus ETag or hash.

### 2.3 Disk layer (IDM's hidden slowness)
- **No assembly step:** preallocate the final file (Windows: `SetEndOfFile`, plus `SetFileValidData` when running elevated, or a sparse file) and have every segment **write straight to its offset** with positional writes. The download is finished the moment the last byte lands.
- Write in large buffers (1–4 MB) on a dedicated I/O thread with an io_uring / IOCP style queue, so network threads never block on disk.
- Keep a tiny sidecar `.dlmeta` file (segment bitmap, ETag, URL, headers) flushed every ~2 s for crash-safe resume.

### 2.4 Resume & link refresh
- Validate resume with `ETag` / `Last-Modified` / `Content-Length`, and send `If-Range`.
- When a signed URL expires (`403` / `410`), **automatically re-run the extractor** on the original page URL and continue from the saved offsets. IDM makes the user do this by hand.

### 2.5 Streams (HLS / DASH)
- Video sites serve hundreds of small fragments (`.ts` / `.m4s`). Speed here comes from **downloading many fragments in parallel** (16–32 at once over H2/H3), not from splitting one file.
- YouTube serves large formats in ~10 MB range chunks and throttles if the `n` parameter isn't solved. The extractor (yt-dlp) handles that.
- Video and audio come as separate streams, so mux them with **ffmpeg `-c copy`** (no re-encode, takes seconds).

---

## 3. "Works on any site" — extraction layer

**Don't write site extractors ourselves.** That's a full-time job; sites change weekly.

| Tool | Role | Notes |
|---|---|---|
| **yt-dlp** | Media extraction for 1,800+ sites: YouTube, Instagram, Facebook, X, TikTok, Reddit, Vimeo, Twitch, SoundCloud and more. Handles **playlists, channels and user pages**. | Use it as the **extractor only** (`--dump-json` / Python API), then hand URLs to *our* engine for download. Must **auto-update** (it often needs patching within days of a site change). |
| **Deno + yt-dlp-ejs** | Needed for YouTube since yt-dlp 2025.11 to solve YouTube's JS challenges. Without it YouTube formats go missing or return errors. | Ship Deno with the app. Only Deno is enabled by default. ([issue #15012](https://github.com/yt-dlp/yt-dlp/issues/15012), [GIGAZINE](https://www.gigazine.net/gsc_news/en/20251113-yt-dlp-required-deno-javascript-runtime)) |
| **PO-token provider plugin** | YouTube now binds PO tokens per video. Use a provider plugin, not manual tokens. | [PO Token Guide](https://github.com/yt-dlp/yt-dlp/wiki/PO-Token-Guide) |
| **gallery-dl** | Image and gallery sites: Instagram photo posts and profiles, Pinterest, DeviantArt, Reddit galleries, Pixiv. | Complements yt-dlp for non-video content. |
| **ffmpeg** | Mux, convert to MP3/M4A, embed thumbnails and metadata, cut. | Bundled. |
| **aria2 / libtorrent** | BitTorrent, magnet links, Metalink. | Optional module. |
| **Generic sniffer** (our own) | For sites with no extractor: the browser extension sees `.m3u8` / `.mpd` / `video/*` / large binary responses and offers them. | This is how IDM's "Download this video" works. |

### Logins (Instagram, Facebook, X, private content)
- Many posts, stories and profiles need you to be logged in. The usual trick, `--cookies-from-browser`, is **unreliable on Windows Chrome/Edge** because of app-bound cookie encryption (Chrome 127+).
- **Better approach:** the **browser extension passes the cookies for that site** to the app through native messaging, along with the page URL. That's also how we get the exact `User-Agent` and `Referer`.
- These sites rate-limit hard. Use polite concurrency for playlist and profile extraction (for example 1–3 items in parallel for Instagram), with backoff. Otherwise the account gets flagged.

### Hard limits (stated up front)
- **DRM content** (Netflix, Disney+, Prime Video, Spotify, Apple Music, Widevine/PlayReady streams) is out of scope. Breaking DRM is illegal in most countries (DMCA / similar laws), and no extractor supports it. The app should detect DRM and say so clearly instead of failing silently.
- Everything else (public or your-own-login video, audio, software, installers, ads and creatives, streams) can be handled technically. Users are responsible for downloading only what they have the right to.

---

## 4. Proposed architecture

```
┌─────────────────────────┐     native messaging (JSON)     ┌──────────────────────────────┐
│ Browser extension (MV3) │ ──────────────────────────────▶ │  Core service (Rust)         │
│ Chrome/Edge/Firefox     │   url, cookies, headers, page   │  • queue + scheduler         │
│ • intercept downloads   │                                 │  • segment engine (tokio)    │
│ • sniff m3u8/mpd/media  │                                 │  • HTTP/1.1/2 (hyper)        │
│ • "Download" overlay    │                                 │  • HTTP/3 (quinn/h3)         │
└─────────────────────────┘                                 │  • disk writer (IOCP)        │
                                                            │  • resume DB (SQLite)        │
┌─────────────────────────┐   local IPC / WebSocket         │                              │
│ Desktop UI (Tauri+React)│ ◀─────────────────────────────▶ │  Extractor bridge ───────────┼─▶ yt-dlp (+Deno, EJS)
│ queue, progress, graphs │                                 │                              ├─▶ gallery-dl
│ playlist picker         │                                 │  Post-processor ─────────────┼─▶ ffmpeg
└─────────────────────────┘                                 └──────────────────────────────┘
```

**Why Rust for the core:** async I/O without a GC, a tiny binary, and mature HTTP/2 and HTTP/3 crates (`hyper`, `reqwest`, `quinn`, `h3`). **Tauri** gives a native-feeling UI at about 10 MB (Electron is about 150 MB). Go is a fine second choice if it's easier for you.

**Flow for a YouTube playlist:**
1. The extension or a pasted link sends the URL to the core.
2. The core runs `yt-dlp --flat-playlist -J` and the UI shows a list with checkboxes and a quality picker.
3. For each selected item, `yt-dlp -J` returns the format URLs and headers.
4. **Our engine** downloads the video and audio streams with segmented parallel ranges.
5. ffmpeg muxes with `-c copy`, then embeds the thumbnail and metadata.
6. Items run 2–4 in parallel, each with its own adaptive connection count, under a global bandwidth cap.

---

## 5. Feature list (parity with IDM, plus extras)

**IDM parity:** browser capture, pause/resume, queue and scheduler, speed limiter, categories by file type, clipboard monitoring, site grabber, batch download, proxy/SOCKS, auth, shutdown-when-done.

**Better than IDM:**
- Adaptive connection count, tail racing, multi-IP and multi-mirror downloading
- HTTP/2 and HTTP/3
- No assembly step (direct-to-final-file writes)
- Automatic link refresh on expiry
- Real playlist, channel and profile downloads with a picker
- Built-in conversion (MP3/M4A/MP4), subtitles, thumbnails, chapters
- Checksum verification (SHA-256 / xxHash) and auto-extract archives
- Torrent and magnet support
- Auto-updating extractors (yt-dlp nightly channel option)

### 5.1 Paste-any-link (IDM can't do this)
IDM's "Add URL" only works with a **direct file link**. Paste a YouTube, Instagram, Facebook or X *page* link into it and you get an HTML page or an error. Ours must accept **any link**:

1. **Paste box plus Ctrl+V anywhere in the app**, plus optional **clipboard watching**: copy a link anywhere in Windows and a small "Download?" toast appears.
2. **Link resolver pipeline** (in order):
   - `magnet:` or `.torrent` → torrent engine
   - Known media site (matches a yt-dlp extractor) → yt-dlp → format/quality picker (or playlist picker)
   - Image/gallery site → gallery-dl
   - Anything else → probe with `GET` + `Range: bytes=0-0`:
     - Binary `Content-Type` or `Content-Disposition: attachment` → direct segmented download
     - `.m3u8` / `.mpd` → stream download
     - HTML page → run yt-dlp's **generic extractor** (finds embedded video, `og:video`, JW Player and similar), then scan the page for downloadable links and show them as a list
3. **Paste many links at once** (one per line) → batch queue.
4. Both the CLI and the UI use the same resolver.

### 5.2 Torrents (later phase)
A full BitTorrent client like qBittorrent, built into the same queue.
- **Engine:** `librqbit` (pure Rust, fast, supports streaming), or `libtorrent-rasterbar` (the engine qBittorrent uses) through FFI.
- **Better than qBittorrent:**
  - **Stream while downloading:** sequential mode plus an HTTP server, so you can play the video in VLC or the app before it finishes.
  - **One queue for everything:** HTTP and torrent downloads share the same bandwidth scheduler and categories.
  - **Web-seed boost:** if a torrent has HTTP web seeds, or the same file exists on an HTTP mirror, use our segmented HTTP engine alongside peers.
  - **Smart defaults:** auto-add public trackers, DHT/PEX/LSD on, uTP, protocol encryption preferred, port forwarding via UPnP/NAT-PMP.
  - **Select files before download**, plus a preview of the torrent contents from the magnet link (metadata fetch).
  - Built-in search plugins, as an optional later extra.

---

## 6. Build roadmap

| Phase | Deliverable |
|---|---|
| **1. Engine MVP** ✅ | Rust CLI: segmented HTTP download, dynamic splitting, adaptive connections, back-off on 429/503, resume, direct writes, paste/clipboard links. |
| **1b. Engine v2** ✅ | **Multiple files at once** (parallel queue with a shared connection budget), tail racing, spreading connections across server IPs, global speed limit. Benchmark against curl, aria2 and IDM on the user's own Wi-Fi. |
| **2. Media** ✅ (core) | yt-dlp, Deno and ffmpeg bridge. Video, audio (MP3/M4A), quality choice, playlists and channels, our engine for HTTPS streams, yt-dlp fallback for HLS/DASH and refused streams. Logged-in sites work via cookies; the smooth path is the phase 4 extension. |
| **3. Desktop app** ✅ (core, IDM look) | Tauri + React app on top of the engine: download list with live progress and per-segment bars, add/paste box, **clipboard watcher** toast, categories, **queue with N files at once**, pause/resume all, speed limiter, scheduler, tray icon, "open folder" / "open file", settings, dark/light theme. |
| **4. Browser integration** ✅ (core, needs a real Chrome test) | MV3 extension for Chrome, Edge and Firefox plus a native messaging host: **takes over browser downloads** (like IDM), "Download with anydl" right-click menu, **floating "Download video" button** on pages with media, sniffs m3u8/mpd/media requests, passes **cookies, Referer and User-Agent** so logged-in and protected downloads work. |
| **5. Speed v3** ✅ (mirrors via Metalink and mirrorlist, SHA-256 check, per-host memory, expired-link refresh; HTTP/2 and HTTP/3 skipped) | HTTP/2 for fragments, HTTP/3 (QUIC), mirrors / Metalink, per-host memory of the best connection count, automatic link refresh. |
| **6. Torrents** ✅ (core: librqbit, file picking, pause/resume, magnet capture in the extension) | librqbit engine, magnet/.torrent, streaming, file selection. |
| **7. Extras** | Site grabber, auto-update, installer. |

**Benchmark plan for phase 1:** test files on Cloudflare, GitHub Releases, a SourceForge mirror, a slow single-origin server and a YouTube 4K video. Measure time-to-complete and average throughput against IDM (8 and 16 connections), aria2 (`-x16 -s16`) and curl.

---

## Sources
- IDM — [Dynamic Segmentation and Performance](https://cn.internetdownloadmanager.com/support/segmentation.html), [Features](https://www.internetdownloadmanager.com/features.html), [Softpedia review](https://www.softpedia.com/reviews/windows/Internet-Download-Manager-24164.shtml)
- yt-dlp — [JS runtime / EJS issue #15012](https://github.com/yt-dlp/yt-dlp/issues/15012), [PO Token Guide](https://github.com/yt-dlp/yt-dlp/wiki/PO-Token-Guide), [GIGAZINE on the Deno requirement](https://gigazine.net/gsc_news/en/20250925-yt-dlp-deno-javascript-runtime), [OSnews](https://www.osnews.com/story/143423/yt-dlp-will-soon-require-a-full-js-runtime-to-overcome-youtubes-js-challenges/)
- Multi-connection tools — [systutorials: aria2/axel/curl](https://www.systutorials.com/multi-connection-multi-part-file-downloading-tools-on-linux/), [tecmint accelerators](https://www.tecmint.com/commandline-download-accelerators-for-linux/), [aria2](https://aria2.github.io)
