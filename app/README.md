# anydl desktop app (phase 3) + browser extension (phase 4)

An IDM-style download manager window on top of the anydl engine.

## Install it (phase 7)
Run `app\src-tauri\target\release\bundle\nsis\anydl_0.1.0_x64-setup.exe`.
- It installs for your Windows account only, to `%LOCALAPPDATA%\anydl`, with no admin prompt. You get Start-menu and desktop shortcuts, plus an uninstaller under Settings → Apps.
- yt-dlp, gallery-dl, Deno and ffmpeg come inside it (`tools` folder), so video sites work on any PC.
- The browser extension is copied to `%LOCALAPPDATA%\anydl\extension`. Load that folder in `chrome://extensions` (Developer mode → Load unpacked).
- On first run anydl registers itself for magnet links and `.torrent` files, and to **start with Windows** in the tray. You can turn that off in Options.
- **yt-dlp keeps itself current:** video sites change often, and an old yt-dlp stops working. anydl runs yt-dlp's own updater once a day, but never while a video download is running. It also updates straight away when a site fails the way an outdated yt-dlp fails, then tries once more. Options → yt-dlp shows the version and has a **Check now** button. Gallery-dl, Deno and ffmpeg update with the next anydl installer.
- **Site Grabber** (toolbar **Grabber**, Tasks menu, or Ctrl+G): give it a start page. It follows the site's links up to the depth you pick (it stays on that site, and can stay under the start page's folder) and collects every file of the types you tick: Documents, Archives, Programs, Video, Audio, Images, or your own endings. It then shows a tick list with a name filter, and adds what you tick to the queue. Each file goes into its category folder, or into one folder you choose. It reads at most 4 pages at a time and stops at the page limit (500 by default). The command line has the same thing: `anydl --grab --depth 1 --types pdf,zip <page>`.
- Uninstalling removes all of that again. Your downloads and download list stay.
- Copies run from the source folder (`target\release`) don't take over what the installed copy registered, and never set start-with-Windows.

Build the installer:
```powershell
cd "D:\My things\downloader\app"; npx @tauri-apps/cli@2 build --bundles nsis
```

## Run it without installing
```powershell
& "D:\My things\downloader\app\src-tauri\target\release\anydl.exe"
```
It needs the `tools` folder (yt-dlp, gallery-dl, Deno, ffmpeg) at `D:\My things\downloader\tools` for video sites; plain files work without it.

## Build it
```powershell
cd "D:\My things\downloader\app\src-tauri"; cargo build --release
```
The first build takes about 8 minutes; later builds take about 2.

## What's in the window
- **Toolbar like IDM:** Add URL, Resume, Stop, Stop All, Delete, Delete Done, Options, Start/Stop Queue, and a **paste box** (IDM doesn't have this).
- **Category tree:** All Downloads → Compressed, Documents, Music, Programs, Video, Images. Also Unfinished, Finished, and the Main download queue. Files are saved into `Downloads\<category>`; turn this off in Options.
- **Download File Info** before every download: title, thumbnail and **quality buttons (4K…360p, MP3, M4A)** for videos. Playlists, galleries and "page with many files" each get a tick-list.
- **Status window** per download: speed, time left, connections, the per-connection segment bar and a speed graph. Pause/Resume keeps progress, even across app restarts.
- **Clipboard watcher:** copy a file or video link and a "Download" toast pops up.
- **Ctrl+V anywhere** pastes links (several at once are queued). Del deletes, Enter opens, Ctrl+N adds a link. Right-click a row for its menu.
- **Tray icon:** closing the window keeps anydl running, so the browser extension keeps working. Use Exit in the tray menu to quit.
- Settings and the download list are saved in `%APPDATA%\dev.anydl.desktop`.

## Torrents (phase 6)
- Paste a **magnet link**, a link to a `.torrent`, or use **Tasks → Open .torrent file… (Ctrl+O)**. You can also drop a `.torrent` file on the window.
- The File Info dialog lists every file in the torrent with its size. Untick what you don't want.
- Downloads go to a folder named after the torrent, inside the category of its biggest file (a movie goes to `Downloads\Video`). The sidebar's **Torrents** entry shows only torrents.
- The status window shows peers, speed and how much of each file has arrived. **Pause/Resume** keeps progress, even across restarts: anydl re-checks what's on disk and fetches only the missing pieces.
- anydl stops sharing (seeding) when a torrent finishes. The speed limit in Options applies to torrents too.
- It listens on port 47322 (TCP + uTP) and asks your router to open it (UPnP), so more peers can reach you. The first time, Windows Firewall may ask whether to allow anydl: allow it on private networks.
- Engine: librqbit (Rust) with DHT, trackers, and TCP + uTP peers.
- Command line: `anydl "magnet:?xt=…"`. `--info` lists the files, and `--items 1,3-5` picks some of them.
- **Magnet buttons on any torrent site:** with the extension and anydl running, the click goes straight to anydl. anydl also registers itself with Windows for magnet links and `.torrent` files, so it can open them even when it's closed. If another torrent app is installed (qBittorrent, say), Windows asks once which app to use: pick anydl and tick "Always". Options → Torrents shows which app Windows uses and opens the Default apps page for you. Windows doesn't let apps change this choice themselves.

## Browser extension (Chrome, Edge, Brave)
Folder: `D:\My things\downloader\extension`

**Install:**
1. Open `chrome://extensions` (or `edge://extensions`).
2. Turn on **Developer mode**.
3. Click **Load unpacked** and pick the `extension` folder.

**What it does:**
- A **"Download this video" button on the top-right corner of every video** while you hover or play it, like IDM. In feeds (Instagram, X, Facebook, Reddit) it sends the post's own link, not the feed page.
- **YouTube playlists:** hovering a playlist card shows **Download playlist**. anydl lists every video with its length, and you tick the ones you want ("8 of 10 ticked"). On a video playing inside a playlist you get two buttons: **Download this video** and **Whole playlist**. Private lists (Watch later, Liked videos) work because your YouTube cookies come along.
- **Right-click** menu: "Download with anydl" for links, videos, images and pages.
- **Clicked magnet links go to anydl** (while it's running; otherwise your usual torrent app gets them).
- **Takes over browser downloads** while anydl is running. If anydl isn't running, the browser downloads normally. You can turn this off in the extension's popup.
- **Logins:** it passes your cookies for that site to anydl, so logged-in Instagram, Facebook and private videos work without `--cookies-from-browser`.
- It also remembers media the page loaded (HLS/MP4) as a fallback when the page link alone isn't enough.

The extension talks to the app on `http://127.0.0.1:47321`. Only browser extensions and local programs are accepted; web pages are refused (HTTP 403).

## Lab pages
- `lab/idm-style.html`: the approved design demo.
- `lab/extension-test.html`: tests the video button without installing the extension. Serve the project folder and open the page.
