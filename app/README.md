# anydl desktop app

The window, queue, tray icon and browser bridge on top of the [engine](../engine/), built with Tauri 2. This page is for developers. [CONTRIBUTING.md](../CONTRIBUTING.md) covers setting up and testing, and [Architecture](../docs/development/architecture.md) shows how the parts fit together. To use anydl, read the [guides](../docs/getting-started.md).

## Build

```powershell
cd app
npx @tauri-apps/cli@2 build --bundles nsis
```

The installer lands in `src-tauri\target\release\bundle\nsis`. For the program alone, run `cargo build --release` in `src-tauri` and start `target\release\anydl.exe`. A copy started from there doesn't take over what the installed copy registered, and never sets start-with-Windows.

It finds the media tools in a `tools` folder at the top of the repository, in the folder anydl installed them to, or on your PATH. Plain files work without them.

### Run beside your own anydl

A normal build has the same ID as the installed app. It opens the same download list, and only one of the two can run at a time. To test with an empty list, give your build another ID in a file such as `src-tauri/target/test.json`, which Git ignores:

```json
{"identifier":"dev.anydl.mytest"}
```

```powershell
npx @tauri-apps/cli@2 build --no-bundle --config src-tauri/target/test.json
```

Its data is then in `%APPDATA%\dev.anydl.mytest`. The browser can only reach one copy, because both use port 47321. Quit the installed app before you test the extension.

### See the window without building

The window also runs in a normal browser, with sample data. From the top of the repository:

```powershell
python -m http.server 8000
```

Then open `http://localhost:8000/app/ui/index.html`. The files are built into the program, so build again to see a change in the real app.

## Code map

| Path | What it does |
|---|---|
| `ui/` | The window, in plain JavaScript. There is no framework and no build step |
| `src-tauri/src/main.rs` | Commands, tray and start-up |
| `src-tauri/src/jobs.rs` | Download list and queue |
| `src-tauri/src/inspect.rs` | Finds out what a link is |
| `src-tauri/src/bridge.rs` | Receives downloads from the extension |
| `src-tauri/src/persist.rs` | Saves and repairs the list and settings |
| `src-tauri/src/tools.rs`, `updater.rs` | Media tools and yt-dlp updates |
| `src-tauri/src/assoc.rs` | Magnet links and `.torrent` files in Windows |
| `src-tauri/src/grab.rs` | Site Grabber |

To add a command that the window can call, write it in `main.rs`, add it to `generate_handler!` there, and give it a pretend answer in `mock` in `ui/app.js`.

## The browser extension

It is in [`extension/`](../extension/), in plain JavaScript without a build step. The installer copies that whole folder, so keep notes and tests out of it.

| File | What it does |
|---|---|
| `background.js` | Takes over downloads, remembers the media each tab and frame played, sends everything to the app |
| `content.js` | The download button on videos |
| `youtube.js` | Runs inside YouTube's page and reads the player's title and qualities |
| `popup.html`, `popup.js` | Settings, pairing and the connection state |

`tests/content.cjs`, `tests/handoff.cjs`, `tests/players.cjs` and `tests/youtube.cjs` run these files with a pretend browser.

## What the installer does

- Installs to `%LOCALAPPDATA%\anydl` for the current user, without admin rights, and copies the extension to `%LOCALAPPDATA%\anydl\extension`.
- On first run the app registers itself for magnet links and `.torrent` files. It never replaces another app's choice.
- Media tools are not included. Each one is downloaded on request, checked against a fixed SHA-256 and kept in `%LOCALAPPDATA%\dev.anydl.desktop\tools`. yt-dlp updates itself once a day, and right away when a site fails the way an outdated yt-dlp fails. The other versions are fixed in each anydl release.
- Uninstalling removes the registrations. Downloads stay.

## Torrents

The engine is librqbit, with DHT, trackers and TCP and uTP peers. It listens on port 47322 and asks the router to open it only if UPnP is turned on. Torrents with file names that could leave the download folder (drive letters, device names such as `CON`) are refused.

## Handover and recovery

The app listens on the loopback interface at port 47321. Paired requests and receipts use AES-256-GCM. Windows DPAPI protects the desktop copy of the pairing key. The extension stores its copy in browser-local extension storage. Anyone with the code can pair, so keep it private.

For an ordinary file, Chrome supplies the suggested name and any known size. The paired desktop stores the encrypted request and opens **Download File Info**. Edit the folder, name, category and description, then choose **Start Download**, **Download Later** or **Cancel**. Chrome can resume the original on an early failure. The extension cancels Chrome's copy once data arrives, you cancel or defer, or the browser's short filename selection window runs out. You can take as long as needed to confirm. If the app reports a later failure while the worker is monitoring, Chrome can start a fresh GET. An expired link, a restart or a lost connection can still require another attempt.

On YouTube, open **Download this video** to pick a quality or audio format directly from the player. Available sizes are estimates. The desktop opens the editable confirmation with that choice selected. It resolves fresh streams at start, with the selected quality as a maximum. If the player lacks details, choose **Find qualities in anydl** for a full lookup.

Recent non-GET requests, unsupported schemes, flagged downloads, playlists and torrent files stay in the browser. The separate context menu and media button still open the file information dialog. Older pending prompts are available from **Browser requests** in the status bar.

The progress window shows the HTTP result of the one-byte range request. HTTP 200 means the request returned the whole response. HTTP 206 needs a valid Content-Range and a strong validator before anydl can safely combine parts. If the server gives no total, the window counts received bytes. Pause can hold a single response open while the app runs. If that connection closes, the transfer must start again.

After updating, check the version shown in the popup. An unpacked extension uses the exact folder Chrome lists under **Details → Loaded from**. Installer updates change the installed folder only. The worker checks for a newer on-disk manifest at browser startup and after handoffs. If versions differ, verify the folder and reload the extension. Changing unpacked folders can change Chrome's extension ID and require pairing again.

## Cookies

Stored browser cookies are encrypted. Each request gets only the cookies whose domain, path and Secure flag match it, so a redirect to another server never receives them. Direct downloads read them in memory. yt-dlp and gallery-dl need a temporary plaintext file, which is removed when the download ends; leftovers from a crash are removed at the next start. Paused and failed jobs keep their encrypted cookies for retries.

## The download list and settings

`downloads.json` and `settings.json` live in `%APPDATA%\dev.anydl.desktop`. Each start keeps the last good copy as `*.json.bak`. If a file is damaged, anydl renames it to `*.broken-<time>.json` (or copies it, if renaming fails), restores the last good copy and tells you. If it can't keep the damaged file, it leaves it untouched and doesn't save changes for that session. A file saved by a newer anydl opens read-only.

Removing a download with its files deletes only that download's own partial file: each job writes a random owner id into its `.anydl` sidecar and remembers the exact name it reserved. A partial that belongs to another download (same link, another job) is never touched.

The queue and resume metadata may contain private URLs. Keep the application data and download folders private. The extension and desktop app must both be updated for pairing.

## Lab pages
- `lab/classic-layout.html`: the approved design demo.
- `lab/extension-test.html`: tests the video button without installing the extension. Start the web server as [above](#see-the-window-without-building) and open `http://localhost:8000/app/lab/extension-test.html`.
