# Architecture

How the parts of anydl work together. Each part's README has the details and a list of its files.

## The parts

```mermaid
flowchart LR
  ext["Browser extension<br>extension/"] -- "encrypted, 127.0.0.1:47321" --> app
  ui["Window<br>app/ui/"] -- "Tauri commands" --> app["Windows app<br>app/src-tauri/"]
  cli["Command line<br>engine/src/main.rs"] --> engine
  app --> engine["Engine<br>engine/"]
  kotlin["Android screens and service<br>mobile/android/"] -- "JSON over JNI" --> core["Android download list<br>mobile/core/"]
  core --> engine
  engine --> tools["yt-dlp, FFmpeg,<br>Deno, gallery-dl<br>(Windows only)"]
  kotlin --> py["yt-dlp inside the app<br>lookup.py"]
```

| Part | Its job | What it doesn't do |
|---|---|---|
| Engine | Finds out what a link is, and downloads it | Knows nothing about windows, queues or settings |
| Windows app | Download list, queue, settings, tray, and the connection to the browser | Doesn't move file data itself |
| Extension | Notices downloads and videos, and hands them over | Doesn't download |
| `mobile/core` | The same as the Windows app's list, for a phone, and videos in small pieces | Doesn't know about screens |
| `mobile/android` | Screens, sharing, the background service, joining video and sound | Doesn't keep the download list itself |

The Windows app and the Android app each have their own download list ([`app/src-tauri/src/jobs.rs`](../../app/src-tauri/src/jobs.rs) and [`mobile/core/src/jobs.rs`](../../mobile/core/src/jobs.rs)). A fix in one may be needed in the other. A fix in the engine reaches both.

## What happens to a download

### From the browser, on Windows

1. Chrome starts a download. [`background.js`](../../extension/background.js) holds Chrome's copy and sends the link, page, name, size and matching cookies to the app.
2. [`bridge.rs`](../../app/src-tauri/src/bridge.rs) checks and decrypts the message, saves it, and only then answers with a receipt. Without a valid receipt, Chrome keeps its download.
3. [`inspect.rs`](../../app/src-tauri/src/inspect.rs) finds out what the link is, and the window shows **Download File Info**.
4. After **Start Download**, `jobs.rs` runs it with the engine. Chrome's copy is cancelled once data arrives.

### A file, in the engine

1. [`probe.rs`](../../engine/src/probe.rs) asks for one byte, to learn the size, the name and whether the server can send parts.
2. [`engine.rs`](../../engine/src/engine.rs) downloads several parts at once and writes them into `<name>.anydl-part`. It adds connections only while they make the download faster.
3. [`meta.rs`](../../engine/src/meta.rs) saves which parts are done in `<name>.anydl`, about every second.
4. When everything is there, the partial file gets its real name.

### A video

- **Windows:** yt-dlp finds the addresses of the streams, the engine downloads them, and FFmpeg joins picture and sound ([`media.rs`](../../engine/src/media.rs)).
- **Android:** the same yt-dlp runs as Python inside the app ([`lookup.py`](../../mobile/android/app/src/main/python/lookup.py)). The engine downloads the streams, and [`Muxer.kt`](../../mobile/android/app/src/main/java/io/github/udlhs/anydl/Muxer.kt) joins them without FFmpeg.
- **Sites yt-dlp doesn't know:** the addresses that the page's player loads are used instead. The extension notices them on Windows, and [`Played.kt`](../../mobile/android/app/src/main/java/io/github/udlhs/anydl/Played.kt) on Android.

## Rules a change must not break

These protect people's files and logins. Most have tests, so a failing test here usually means the change is wrong, not the test.

1. **Never join parts of two different files.** Resume only if the server proves it is still the same file. If that isn't certain, start over. Tests: [`identity.rs`](../../engine/tests/identity.rs), [`integrity.rs`](../../engine/tests/integrity.rs).
2. **Cookies and logins go only to the site they belong to,** also after a redirect or a refreshed link, and never to mirrors. Test: [`credentials.rs`](../../engine/tests/credentials.rs).
3. **Never delete or overwrite a file that isn't the download's own.** Each partial file records which download it belongs to.
4. **Names from a server or a torrent can't leave the download folder.**
5. **Only a paired extension may give the app a download.** Any other program or web page is refused.
6. **The browser's copy is given up only when anydl has the download.** If anything goes wrong before that, the browser carries on. Test: [`handoff.cjs`](../../tests/handoff.cjs).
7. **A damaged list or settings file is never thrown away.** See [`persist.rs`](../../app/src-tauri/src/persist.rs).
8. **Programs that anydl downloads are checked** against a SHA-256 before they run.
9. **No telemetry, and no protected (DRM) media.** If your change stores something new or connects to somewhere new, update [PRIVACY.md](../../PRIVACY.md).

## Other documents

| Document | What it is |
|---|---|
| [Releasing](releasing.md) | Steps for a new version, for maintainers |
| [VERIFICATION.md](../../VERIFICATION.md) | What was tested in each version, and what wasn't |
| [Review of 0.1.2](review-0.1.2.md) | The problems behind many of the rules above |
| [Research](research.md) and [mobile research](mobile-research.md) | Notes from before the code was written. Some plans changed, so trust the code and the READMEs over them |
| [Benchmarks](../../bench/results.md) | Speed measurements, with their limits |
