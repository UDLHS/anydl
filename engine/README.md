# anydl engine

The download engine, in Rust. The Windows app, the Android app and the command-line tool all use it. This page covers the command line and how the engine works. [Architecture](../docs/development/architecture.md) shows how it fits with the other parts.

## Build
```powershell
cd engine
cargo build --release
```
The program is `target\release\anydl.exe`.

## Use
```powershell
anydl https://example.com/big.iso          # one link
anydl -c                                   # every link in the clipboard (copy a whole message, then run this)
anydl -i links.txt                         # every link in a text file
anydl -o D:\Downloads -n 16 <link>         # folder, at most 16 connections
anydl --fixed -n 8 <link>                  # exactly 8 connections, no auto-tuning
anydl --info <link>                        # just show what the link is
```
- Saves to your Downloads folder by default.
- **Ctrl+C pauses.** Run the same command again to use the last valid checkpoint. Transfers without a safe range validator restart from zero.
- Set `ANYDL_DEBUG=1` to see the connection controller's decisions.

## Any link
Paste any link. anydl tries these in order until something is found:
1. **Direct file** → our multi-connection engine
2. **Video or audio** (YouTube, TikTok, X, Facebook, Instagram, about 1,800 sites, plus videos embedded in any page) → yt-dlp
3. **Images and galleries** (Instagram photos, X images, TikTok slideshows, Imgur, Pinterest, Reddit, Wikimedia, about 300 sites) → gallery-dl
4. **Anything else** → anydl reads the page and finds the files it links to (installers, archives, videos, PDFs). It downloads up to 3 straight away; with more (download pages with many versions) it lists them so you can paste the one you want, or use `--all`.

Needs the `tools` folder (yt-dlp, gallery-dl, Deno, FFmpeg): run `anydl --install-tools`, or put them in `tools` at the top of the repository. It's found automatically.
```powershell
anydl "https://www.youtube.com/watch?v=..."          # best quality, video + audio merged
anydl -q 720 <link>                                  # at most 720p (also 1080, 1440, 2160, 4k)
anydl -a <link>                                      # audio only, MP3
anydl -a m4a <link>                                  # audio only, M4A
anydl <playlist or channel link>                     # whole playlist, into its own folder, 3 at a time
anydl --items 1-5 <playlist link>                    # only some items
anydl --info <playlist link>                         # list what's in it
anydl --cookies-from-browser edge <instagram link>   # sites that need you logged in
```
- **How it works:** yt-dlp finds the real streams, **our engine downloads them** (multi-connection, with the headers and chunk size the site expects), and ffmpeg merges video + audio or converts the audio.
- **Quick look:** the desktop app reads the title, length and qualities of a single YouTube video from its page with one request (`src/youtube.rs`). If the page doesn't settle it, yt-dlp is asked.
- **Fallback:** if a site refuses our engine (TikTok), or the stream is HLS/DASH fragments (SoundCloud), yt-dlp downloads that stream itself, 8 fragments at a time.
- **Tested working:** YouTube (video, audio, playlists), TikTok, X (1080p video), Facebook (public), SoundCloud, Imgur, Wikimedia, W3Schools embedded video, 7-Zip and VLC download pages. YouTube was 16% faster than yt-dlp's own download (110 s vs 130 s, 96 MB).
- **Login needed** — use the browser cookie option for sites that require authentication. The paired desktop extension can also supply cookies when enabled.
- DRM-protected media (Netflix, Spotify, etc.) is detected and refused.

## Speed
- **Mirrors** — eligible public HTTPS downloads can use up to four additional servers after discovering a SHA-256 digest through a same-origin Metalink response. Candidate size and prefix checks filter out obvious mismatches. The engine verifies the full digest before publishing a mixed-source file.
- **Checksum:** when the site publishes a SHA-256 (Metalink), the finished file is checked against it. If the check fails, the file is deleted.
- **Per-site memory:** the best connection count for each server is saved in `%LOCALAPPDATA%\anydl\hosts.json` for 30 days, so the next download starts at full speed instead of ramping up.
- **Expired links:** signed download links (CDNs, file hosts) stop working after a while. On a 403 or 404, anydl asks the original link for a fresh one and carries on, but only if the fresh link is the same file: same size and strong validator, and the same host, port and path with only the signature changed.
- Cookies are never sent to mirrors, and logged-in downloads don't use mirrors.
- `anydl --info <link>` lists the mirrors found and the published checksum.
- **Not done:** HTTP/2 and HTTP/3. A single file over several HTTP/1.1 connections is already as fast as HTTP/2. HTTP/3 support in reqwest is still experimental.
- **Honest limit:** on a slow line (about 1 MB/s here), one good server already fills it. Mirrors help when the server you're sent to is slower than your line.

## What it does today
- **Dynamic segmentation:** a free connection takes a range nobody has started, or splits the one that would finish last.
- **Adaptive connections:** starts with 8 and tries 4 more at a time, keeping them only if total speed rises by more than 10%. Re-checks every 30 s.
- **Keep-alive chunks:** each connection asks for about 4 s of data at a time and reuses the same connection, so splitting never drops a connection.
- **Handles "too busy" replies:** on a 429/503 it drops to what the server tolerates and honors `Retry-After`, then probes back up by one connection every 5 s.
- **Writes into one file from the start** (`<name>.anydl-part`, sparse on NTFS) and renames it when it is complete. There's no "assembling" step at the end.
- **Resume** checks the original and final URLs, length, byte partition and validators. Segmented transfers require a strong ETag or an eligible Last-Modified date. The final URL must be the same, or differ only in a signed link's signature parameters with the same strong ETag (an ETag only identifies a version of one resource, RFC 9110 §8.8.3). A conflicting or unverifiable partial is preserved, and a separate file is created with a numbered suffix. Do not manually edit partials or sidecars.
- **Credentials stay with their site.** Authorization and Proxy-Authorization go only to the origin they were given for; cookies follow RFC 6265 domain, path, Secure and expiry rules for every request. Worker connections never follow redirects: a link that starts redirecting mid-download goes through the same identity check as a refresh.
- **Checkpoints:** received data is written at least every second and progress saved every second while it arrives, so a hard kill loses about one to two seconds of transfer.
- **Finds links anywhere:** pasted text, clipboard or files.
- **Recognizes every link type:** direct file, web page, HLS/DASH stream, torrent or magnet.
- **Uses Windows' own TLS (Schannel)**, like curl and Edge. On Android it uses rustls. It identifies honestly first and uses a browser user agent only if the server refuses.

## Code map

| File | What it does |
|---|---|
| `src/main.rs` | The command line |
| `src/lib.rs` | The modules that the apps use, and the version |
| `src/resolve.rs` | Pulls links out of text and decides what each one is |
| `src/probe.rs` | Size, range support and file name |
| `src/engine.rs` | Shares a file among connections, decides how many to use, writes to disk |
| `src/meta.rs` | The resume file, and whether a link is still the same file |
| `src/auth.rs` | Logins and cookies, and which server may get them |
| `src/hosts.rs` | Remembers the best number of connections for each server |
| `src/mirrors.rs` | Finds other servers with the same file |
| `src/media.rs` | Videos, playlists and galleries, with yt-dlp, FFmpeg and gallery-dl |
| `src/youtube.rs` | Reads the title and qualities of one YouTube video with a single request |
| `src/toolkit.rs` | Downloads and checks those separate programs |
| `src/scan.rs` | Finds the files that a web page links to |
| `src/grab.rs` | Site Grabber: follows a site's links |
| `src/torrent.rs` | Torrents, with librqbit |

## Tests

| File | What it checks |
|---|---|
| `tests/integrity.rs` | Finished files have the right bytes, also when a server misbehaves |
| `tests/identity.rs` | Resume continues only the same file |
| `tests/credentials.rs` | Logins reach only their own site |
| `tests/mislabelled.rs`, `tests/pages.rs` | Files sent as web pages, and links that open a download page |
| `tests/common/mod.rs` | The small local web server the tests use. `mobile/core` uses it too |

Unit tests are at the end of the source files. One of them needs the internet and runs only on request; the command is above it in `src/youtube.rs`.

The programs for video sites are looked for in `ANYDL_TOOLS`, a `tools` folder next to or above the program, the folder anydl installs them to, and then PATH.

## Reliability checks

Run these commands from the top of the repository. All test commands are in [CONTRIBUTING.md](../CONTRIBUTING.md#tests). The engine tests use local servers and temporary folders.

~~~powershell
cargo test --release --locked --manifest-path engine/Cargo.toml
cargo build --locked --release --manifest-path engine/Cargo.toml
node --test tests/recovery.cjs
node bench/local.cjs --label mine
~~~

`bench/local.cjs` serves deterministic data from a local server (with ranges, without ranges, with 40 ms latency, and throttled to 4 MB/s per connection) at 100 KB to 100 MB, runs anydl and curl in a shuffled order after a discarded warm-up, checks every output's SHA-256 against the source, and writes a JSON report to `bench/results/`. `--baseline <older anydl.exe>` adds the same runs with another build, for before/after comparisons. `--quick` skips 100 MB. No internet traffic.

`bench/bench.ps1` compares anydl with curl, aria2 and IDM on real downloads. Build the release program first. For example, `bench/bench.ps1 -Rounds 10 -SkipIdm` runs ten rounds without IDM, and `-Urls` chooses the files. Each tool downloads the file once per round. The report includes medians for successful trials and compares SHA-256 values against the first successful result. This checks agreement between tools. It does not authenticate the source.
