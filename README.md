# anydl

A free, open-source download manager for Windows and Android. It downloads files over several connections at once, continues after interruptions, and handles videos, playlists, torrents and more. On Windows, a browser extension hands your downloads over to it. On Android, you share a link to it from any app.

![The anydl window on Windows](docs/images/main-window.png)

| | Windows | Android |
|---|---|---|
| **Download** | [Latest installer](https://github.com/UDLHS/anydl/releases/latest) | [Latest APK](https://github.com/UDLHS/anydl/releases?q=mobile) |
| **Needs** | 64-bit Windows 10 or 11 | Android 11 or newer, 64-bit ARM (most phones since 2018) |
| **Walkthrough** | [Set up and use on Windows](#windows-walkthrough) | [Set up and use on Android](#android-walkthrough) |

## What it does

- **Several connections per file**, as many as actually help. One connection when the server allows no more.
- **Safe resume.** It continues only when the server confirms it is still the same file.
- **Videos, music and playlists** from many sites, with a choice of quality or sound only.
- **Torrents and magnet links,** with a choice of files.
- **Files behind a login,** using your browser's logins on Windows, or a sign-in inside anydl on Android.
- **Windows only, for now:** MP3, image galleries, and the Site Grabber, which collects every PDF, image or other file type from a website.
- **No ads, accounts or telemetry.** See [PRIVACY.md](PRIVACY.md).

## Windows walkthrough

### 1. Install the app

1. Download `anydl_<version>_x64-setup.exe` from the [latest release](https://github.com/UDLHS/anydl/releases/latest).
2. The installer isn't code-signed yet, so check it. Run this in PowerShell with your file's name, and compare the result with the SHA-256 on the release page:

   ```powershell
   Get-FileHash "$env:USERPROFILE\Downloads\anydl_0.1.14_x64-setup.exe"
   ```

3. Run the installer. If Windows shows "Windows protected your PC" and the SHA-256 matched, choose **More info → Run anyway**.
4. Start **anydl** from the Start menu and answer the welcome questions. Keep **Start with Windows** ticked, because the browser can only send downloads while anydl is running.

### 2. Connect your browser

The extension sends your browser's downloads to anydl. It works in Chrome, Edge and Brave, and takes about two minutes to set up. It isn't in the Chrome Web Store: the installer already put it on your PC, and you load it from there. Leave anydl running.

**Add the extension to the browser**

1. Type `chrome://extensions` in the address bar and press Enter. In Edge it is `edge://extensions`, in Brave `brave://extensions`.
2. Turn on **Developer mode**. In Chrome the switch is at the top right.
3. Click **Load unpacked**. A window for choosing a folder opens.
4. Click the address bar of that window, paste this and press Enter:

   ```
   %LOCALAPPDATA%\anydl\extension
   ```

5. Click **Select Folder**. anydl now appears in the list of extensions.
6. Click the puzzle icon next to the browser's address bar, then the pin next to anydl. Its icon now stays visible.

**Pair it with the app**

Pairing makes sure that only your extension can send downloads to anydl. You do it once.

1. In the anydl app, open **Help → Browser extension** and copy the private code. Don't share it.
2. In the browser, click the anydl icon.
3. Click **Pair with desktop app**, paste the code and click **Pair**.

The popup should now say **Connected**:

<img src="docs/images/extension-popup.png" alt="The extension popup, connected" width="290">

**Test it:** click any download link in the browser. anydl should open **Download File Info**. If the popup says **Disconnected** instead, see [If something is wrong](docs/browser-extension.md#if-something-is-wrong).

You can skip this step and paste links into anydl yourself.

### 3. Download a file

1. Click a download in your browser, or paste a link into the box at the top right of anydl and click **Download**.
2. Check the name and folder, then choose **Start Download**. **Download Later** puts it in the queue instead.

   ![Download File Info](docs/images/download-file-info.png)

3. Double-click a running download to see its progress, or to pause and resume it.

### 4. Download a video or music

1. Play the video in your browser for a few seconds, then click the anydl button at its top right corner. You can also paste the page's link into anydl.
2. The first time, anydl lists the free programs it needs for videos. Click **Install** once.
3. Pick a quality, or **MP3** or **M4A** for sound only. For a playlist, tick the videos you want.

   ![Choosing a video quality](docs/images/video-quality.png)

If pasting the link finds no video, use the button in the browser. Some sites play their videos inside another site's player, and only the extension can see those.

### 5. More things to download

| To download | Do this |
|---|---|
| A torrent | Paste the magnet link, press **Ctrl+O**, or drop the `.torrent` file on the window. Untick the files you don't want |
| Many files from one website | Open **Grabber** (**Ctrl+G**), enter the start page and choose the file types |
| Several links | Copy the text they are in and press **Ctrl+V** in anydl |
| Things later | Choose **Download Later** for each, then **Start Queue** |

The folder, speed limit and number of downloads at once are in **Options**.

### 6. Update

From 0.1.12 on, anydl updates itself. It gets a new version in the background and installs it while its window is closed and nothing downloads, or when you exit it. If you don't want to wait, click **Update to…** at the bottom of the window. You can turn this off in Options.

An older version needs one last update by hand: run the new installer over it. Your list, settings and pairing stay. If the extension's popup then says **Update needed**, open `chrome://extensions` and click the reload icon on the anydl card.

## Android walkthrough

### 1. Install the app

1. On the phone, open the [mobile releases](https://github.com/UDLHS/anydl/releases?q=mobile) and download the newest `anydl-mobile-<version>.apk`.
2. Open the file. Android asks once whether your browser may install apps. Allow it, go back and choose **Install**.
3. Open anydl and allow notifications if you want to know when a download is done.
4. Open **Settings** (top right) and tap **Allow** next to **Never stop downloads**. Some phones otherwise stop long downloads to save battery.

### 2. Download from any app

1. In TikTok, YouTube, your browser or another app, tap **Share** and pick **anydl**. In some apps it is behind **More**.
2. Wait while anydl finds the video or file. It usually takes a few seconds, and up to half a minute on sites it doesn't know.
3. Pick a quality, or sound only, and tap **Download**. The button shows the size when it is known.

You can go back to the other app. The download continues in the background, also with the screen off.

You can also copy a link and open anydl, which offers to download it. Or tap **Paste** at the bottom of the screen.

### 3. Torrents

Tap a magnet link in your browser, open a `.torrent` file, or paste the magnet link into anydl. Untick the files you don't want, then tap **Download**.

### 4. When anydl can't find the video

- **"Sign in to download this":** tap the sign-in button and log in to the site. anydl then continues with the download. Your password goes to the site, not to anydl.
- **"Can't download this":** tap **Look at the page**, if it is there. Play the video in the page that opens, then tap **Download this page**.

You can also sign in beforehand under **Settings → Sign-ins**. **Another site** there works for places such as a university. "Continue with Google" doesn't work, because Google doesn't allow signing in inside other apps.

### 5. Find, play and remove your downloads

- Files are saved in `Download/anydl` on the phone.
- Tap a finished download to open it. Videos and music play inside anydl.
- Tap the three dots next to it for more, such as **Share** and **Remove**. Remove asks whether to keep the file or delete it too.
- Tap the round button on a running download to pause or resume it.

### 6. Useful settings

| Setting | What it does |
|---|---|
| Video quality | The quality chosen first |
| Only on Wi-Fi | Downloads wait while you are on mobile data |
| Speed limit | Leaves some internet for other apps |
| Play videos and music | In anydl, or in the phone's own player |
| Video site support | Updates itself daily. Tap **Check** if a site stops working |

### 7. Update

From 0.1.4 on, anydl gets new versions by itself on Wi-Fi, and a card at the top tells you about them. The first time, tap **Update now** and allow anydl to install its updates. After that, on Android 12 or newer, they install while anydl isn't on screen. You can turn this off in Settings.

An older version needs one last update by hand: download the newer APK and open it. Your list and settings stay.

The Android app can't do everything yet. See [what's missing](mobile/README.md#the-app).

## Guides

| Guide | What it covers |
|---|---|
| [Getting started](docs/getting-started.md) | Windows: installing, first start, updating, uninstalling |
| [Browser extension](docs/browser-extension.md) | Windows: setting it up, pairing, settings, updating |
| [User guide](docs/user-guide.md) | Windows: downloads, videos, torrents, Site Grabber, queue, options |
| [Troubleshooting](docs/troubleshooting.md) | Windows: slow downloads, logins, Resume, videos |
| [anydl for Android](mobile/README.md) | How the Android app works, what is tested, building it |
| [Changelog](CHANGELOG.md) | What changed in each version |

## For developers

| Folder | What it is |
|---|---|
| [`engine/`](engine/) | Download engine and command-line tool, in Rust |
| [`app/`](app/) | Desktop app, built with Tauri 2 |
| [`extension/`](extension/) | Browser extension (Manifest V3) |
| [`mobile/`](mobile/) | Android app, with [its own releases](https://github.com/UDLHS/anydl/releases?q=mobile) |
| [`tests/`](tests/) | Browser handover and crash recovery tests |
| [`bench/`](bench/) | Speed comparisons with curl, aria2 and IDM |
| [`docs/development/`](docs/development/) | [Architecture](docs/development/architecture.md), [releasing](docs/development/releasing.md) and research notes |

**Want to help?** Start with [CONTRIBUTING.md](CONTRIBUTING.md). It covers setting up, testing and pull requests for each part.

To build the Windows installer, you need the Rust toolchain and Node.js:

```powershell
cd app
npx @tauri-apps/cli@2 build --bundles nsis
```

[VERIFICATION.md](VERIFICATION.md) lists what has been tested and what hasn't.

## Responsible use

anydl is a general-purpose download manager. Download only content you own, content that is freely licensed, or content you otherwise have the right to save, and respect each site's terms. anydl doesn't break DRM: Netflix, Spotify and other protected services are out of scope, and DRM-protected media is refused.

anydl is an independent project, not affiliated with or endorsed by any site or product named in this repository. Internet Download Manager (IDM) is a trademark of Tonec Inc. It's named here only as a comparison point in the benchmarks and research notes.

## License

[MIT](LICENSE). The libraries inside anydl and the separate media tools keep their own licenses; see [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

Found a security problem? See [SECURITY.md](SECURITY.md).
