# anydl desktop app (phase 3) + browser extension (phase 4)

A classic download-manager window on top of the anydl engine.

## Install it (phase 7)
Run `app\src-tauri\target\release\bundle\nsis\anydl_<version>_x64-setup.exe` (the version is in `engine/Cargo.toml`).
- It installs for your Windows account only, to `%LOCALAPPDATA%\anydl`, with no admin prompt. You get Start-menu and desktop shortcuts, plus an uninstaller under Settings → Apps.
- yt-dlp, gallery-dl, Deno and FFmpeg are **not** inside it. The first time you open a video link, anydl lists what it needs, with licenses and sizes, and downloads it from the official release pages when you click **Install**. Each download is checked against a fixed SHA-256 and kept in `%LOCALAPPDATA%\dev.anydl.desktop\tools`. Options → Media tools shows what is installed. If you already have these programs on your PATH, anydl uses yours and doesn't update them.
- The browser extension is copied to `%LOCALAPPDATA%\anydl\extension`. Load that folder in `chrome://extensions` (Developer mode → Load unpacked).
- On first run anydl registers itself for magnet links and `.torrent` files, and asks whether to watch the clipboard, start with Windows and open a router port for torrents. All three are off unless you turn them on, and can be changed in Options.
- **yt-dlp keeps itself current:** video sites change often, and an old yt-dlp stops working. anydl runs yt-dlp's own updater once a day, but never while a video download is running. It also updates straight away when a site fails the way an outdated yt-dlp fails, then tries once more. Options → yt-dlp shows the version and has a **Check now** button. The versions of gallery-dl, Deno and FFmpeg are fixed in each anydl release.
- **Site Grabber** (toolbar **Grabber**, Tasks menu, or Ctrl+G): give it a start page. It follows the site's links up to the depth you pick (it stays on that site, and can stay under the start page's folder) and collects every file of the types you tick: Documents, Archives, Programs, Video, Audio, Images, or your own endings. It then shows a tick list with a name filter, and adds what you tick to the queue. Each file goes into its category folder, or into one folder you choose. It reads at most 4 pages at a time and stops at the page limit (500 by default). The command line has the same thing: `anydl --grab --depth 1 --types pdf,zip <page>`.
- Uninstalling removes all of that again. Your downloads and download list stay.
- Copies run from the source folder (`target\release`) don't take over what the installed copy registered, and never set start-with-Windows.

Build the installer:
```powershell
cd app; npx @tauri-apps/cli@2 build --bundles nsis
```

## Run it without installing
```powershell
.\app\src-tauri\target\release\anydl.exe
```
It finds media tools in a `tools` folder at the top of the repository, or the ones anydl installed. Plain files work without them.

## Build it
```powershell
cd app/src-tauri; cargo build --release
```
The first build takes about 8 minutes; later builds take about 2.

## What's in the window
- **Toolbar:** Add URL, Resume, Stop, Stop All, Delete, Delete Done, Options, Start/Stop Queue, and a **paste box**.
- **Category tree:** All Downloads → Compressed, Documents, Music, Programs, Video, Images. Also Unfinished, Finished, and the Main download queue. Files are saved into `Downloads\<category>`; turn this off in Options.
- **Download File Info** before every download: title, thumbnail and **quality buttons (4K…360p, MP3, M4A)** for videos. Playlists, galleries and "page with many files" each get a tick-list.
- **Status window** per download: speed, time left, connections, the per-connection segment bar and a speed graph. Direct downloads resume when the server supports ranges and provides a reliable version identifier. Other direct downloads restart from zero.
- **Clipboard watcher** (optional): copy a file or video link and a "Download" toast pops up.
- **Ctrl+V anywhere** pastes links (several at once are queued). Del deletes, Enter opens, Ctrl+N adds a link. Right-click a row for its menu.
- **Tray icon:** closing the window keeps anydl running, so the browser extension keeps working. Use Exit in the tray menu to quit.
- Settings and the download list are saved in `%APPDATA%\dev.anydl.desktop`.

## Torrents (phase 6)
- Paste a **magnet link**, a link to a `.torrent`, or use **Tasks → Open .torrent file… (Ctrl+O)**. You can also drop a `.torrent` file on the window.
- The File Info dialog lists every file in the torrent with its size. Untick what you don't want.
- Downloads go to a folder named after the torrent, inside the category of its biggest file (a movie goes to `Downloads\Video`). The sidebar's **Torrents** entry shows only torrents.
- A new torrent never writes over files that are already there: if a file or folder with the torrent's name exists, anydl stops and says so. Torrents with file names that could leave the download folder (drive letters, device names such as `CON`) are refused.
- **Delete with files** removes only the files the torrent lists; your own files in the same folder stay, and a folder is removed only once it is empty.
- The status window shows peers, speed and how much of each file has arrived. **Pause/Resume** keeps progress, even across restarts: anydl re-checks what's on disk and fetches only the missing pieces.
- anydl stops sharing (seeding) when a torrent finishes. The speed limit in Options applies to torrents too.
- It listens on port 47322 (TCP + uTP) and, if you turn it on in Options, asks your router to open it (UPnP), so more peers can reach you. Other peers can see your IP address, and anydl uploads parts of the files while it downloads. The first time, Windows Firewall may ask whether to allow anydl: allow it on private networks.
- Engine: librqbit (Rust) with DHT, trackers, and TCP + uTP peers.
- Command line: `anydl "magnet:?xt=…"`. `--info` lists the files, and `--items 1,3-5` picks some of them.
- **Magnet buttons on any torrent site:** with the extension and anydl running, the click goes straight to anydl. anydl also registers itself with Windows for magnet links and `.torrent` files, so it can open them even when it's closed. If another torrent app is installed (qBittorrent, say), Windows asks once which app to use: pick anydl and tick "Always". Options → Torrents shows which app Windows uses and opens the Default apps page for you. Windows doesn't let apps change this choice themselves.

## Browser extension (Chrome, Edge, Brave)
Folder: `extension` in the repository, or `%LOCALAPPDATA%\anydl\extension` once installed

**Install:**
1. Open `chrome://extensions` (or `edge://extensions`).
2. Turn on **Developer mode**.
3. Click **Load unpacked** and pick the installed extension folder. If upgrading, reload the unpacked extension and refresh open media tabs.
4. In anydl, open **Help → Browser extension**. Copy the private code into **Pair with desktop app** in the extension popup. Choose **Pair** and check that the popup says **connected**.
5. Sites you are signed in to in the browser just work: the extension passes the cookies of the download link and its page to the paired app. Untick **Use my browser logins** in the popup to turn that off. Keep the pairing code private.

**What it does:**
- A **"Download this video" button on the top-right corner of every video** while you hover or play it. In feeds (Instagram, X, Facebook, Reddit) it sends the post's own link, not the feed page.
- **YouTube playlists:** hovering a playlist card shows **Download playlist**. anydl lists every video with its length, and you tick the ones you want ("8 of 10 ticked"). On a video playing inside a playlist you get two buttons: **Download this video** and **Whole playlist**. Private lists use your browser login.
- **Right-click** menu: "Download with anydl" for links, videos, images and pages.
- **Clicked magnet links go to anydl** (while it's running; otherwise your usual torrent app gets them).
- **Takes over browser downloads** while anydl is running. If anydl isn't running, the browser downloads normally. You can turn this off in the extension's popup.
- **Logins** come from the browser; there is nothing to sign in to in anydl. Stored browser cookies are encrypted. Each request gets only the cookies whose domain, path and Secure flag match it, so a redirect to another server never receives them, and Authorization headers never leave the site they were given for. Direct downloads read the cookies in memory. Video and image downloads (yt-dlp, gallery-dl) need a temporary plaintext cookie file, which is removed when the download ends; leftovers from a crash are removed at the next start. Paused or failed jobs keep their encrypted cookies for retries. Remove the job to release them.
- Media URLs observed by the extension can be used as a fallback when the page link fails.

### Handover and recovery

The app listens on the loopback interface at port 47321. Paired requests and receipts use AES-256-GCM. Windows DPAPI protects the desktop copy of the pairing key. The extension stores its copy in browser-local extension storage. Anyone with the code can pair, so keep it private.

Chrome continues the transfer until the app has saved the encrypted request and returned a valid receipt. If the app closes after accepting the request, the next launch reopens the download dialog. Closing that dialog dismisses the request. If a receipt is lost or Chrome finishes first, both a browser copy and an anydl prompt may remain. Check the browser history before starting another copy.

### Your download list and settings

`downloads.json` and `settings.json` live in `%APPDATA%\dev.anydl.desktop`. Each start keeps the last good copy as `*.json.bak`. If a file is damaged, anydl renames it to `*.broken-<time>.json` (or copies it, if renaming fails), restores the last good copy and tells you. If it can't keep the damaged file, it leaves it untouched and doesn't save changes for that session. A file saved by a newer anydl opens read-only.

Removing a download with its files deletes only that download's own partial file: each job writes a random owner id into its `.anydl` sidecar and remembers the exact name it reserved. A partial that belongs to another download (same link, another job) is never touched.

The queue and resume metadata may contain private URLs. Keep the application data and download folders private. The extension and desktop app must both be updated for pairing.

## Lab pages
- `lab/classic-layout.html`: the approved design demo.
- `lab/extension-test.html`: tests the video button without installing the extension. Serve the project folder and open the page.
