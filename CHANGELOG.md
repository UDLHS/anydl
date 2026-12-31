# Changelog

## 0.1.14 (unreleased)

- **A banner tells you about a new version,** in the window and in the phone app, with **Update now**, **What's new** and **Later**. If you do nothing, anydl still updates itself when it isn't in use.
- **Android: Update now does the rest.** One tap downloads the new version and installs it as soon as no download is running.

## 0.1.13 (2026-12-31)

- **A window tells you when a download is complete,** also while anydl is closed to the tray. It has buttons to open the file or its folder. Turn it off with **Don't show this again**, or in Options.
- **Videos start sooner.** anydl gets the video links while you choose the quality and folder, not after you click Start Download.

## 0.1.12 (2026-12-31)

- **anydl updates itself.** It gets a new version in the background and installs it while its window is closed and nothing downloads, or when you exit it. To update at once, click **Update to…** at the bottom of the window. Every update is checked against the project's signature. You can turn this off in Options. This is the last version you have to download by hand.
- **Android: anydl updates itself too,** on Wi-Fi. Allow it once; from Android 12 on, later versions then install while anydl isn't on screen.
- The browser extension reloads itself after an update, without waiting for a download.

## 0.1.11 (2026-12-30)

Security fixes. Please update. (0.1.10 was withdrawn before anyone downloaded it.)

- **A settings file in Downloads can no longer run commands.** yt-dlp also read `yt-dlp.conf` from the folder anydl was started in, and opening a `.torrent` starts anydl in that file's folder. A site could put such a file there. Your own yt-dlp settings in your user folder still work.
- **A program can't pose as a video.** A page could describe a `.bat` or `.exe` file as a video, and anydl kept that ending. Videos, sound and pictures now always get a media ending.
- **Downloads are marked as coming from the internet, as browsers do.** Windows then checks programs with SmartScreen and opens Office documents in Protected View. The mark holds the site's address, never the full link.
- anydl's window runs only its own code and can't send anything to other sites, even if a page's title or picture address tries to.
- Invisible characters that make `holidayexe.mp4` out of a program's name are removed from file names. More names that Windows reserves for devices are refused.
- Web pages and `.torrent` files that never end are cut off instead of filling the memory.
- Web pages can't open anydl by faking clicks on magnet links.
- Tools are no longer looked for in folders above the one anydl is installed in, such as `C:\tools`.
- A page whose address ends in just a word such as `/zip` or `/bat` is read as a page again, so the video on it is found.
- **YouTube Mixes open, and within seconds.** Downloading a Mix ended with "This playlist type is unviewable". anydl now lists its first 25 videos. For My Mix, which YouTube shows only to you, it uses the public Mix of the same song.
- **Android: playlists, channels and Mixes.** Tick the videos you want and pick one quality for all. Only the first video was taken before.
- **YouTube downloads go on when YouTube moves the video to another server.** They stopped with "the link now redirects elsewhere". On Android they also go on after switching between mobile data and Wi-Fi, or when a link has expired.
- The three choices in the welcome window are now ticked for new users: watching the clipboard, starting with Windows and opening a router port for torrents. Nothing is on until you save, and your own choices don't change when you update.

## 0.1.9 (2026-12-28)

- **Download this video now gets the video on sites with a player from another site.** anydl used to offer the player's web page as an .html file. It now takes the video the browser is playing, with all its qualities, and names it after the page. If it can't find a video, it says so and doesn't offer the page.
- Many video servers only answer their own player. anydl now tells them which player the video came from, both when it looks at the video and when it downloads it.
- The extension remembers what a page played after Chrome puts it to sleep, and no longer mixes up the video with ads or with the episode before.
- A stream with only one quality is no longer offered as audio.

## 0.1.8 (2026-12-25)

- **A pasted YouTube link opens Download File Info much sooner.** anydl used to run yt-dlp's full lookup just to show the title and qualities, and then again for the download. It now reads them from the video page with one request. Playlists, live, private and age-restricted videos are still looked up by yt-dlp.
- Preview thumbnails are no longer listed as extra low qualities such as 90p, 45p and 27p.

## 0.1.7 (2026-12-21)

- **Jupyter notebooks and other files that a site wrongly labels as web pages are no longer offered as MP3.** Moodle does this with `.ipynb` files. anydl now looks at the start of the file, shows its real name and size, and downloads it as a file. Login and error pages are still not saved in its place.
- **Files on GitHub download from their preview page.** A link such as `github.com/…/blob/main/slides.pdf` opens a page, not the file, and failed with "the server sent a web page instead of the file". anydl now gets the file itself. This also works for GitLab, Hugging Face, Codeberg and Bitbucket.
- **Any web page can be saved as an .html file, like in IDM.** A page with nothing else to download used to end with "No video, audio, images or downloadable files found". anydl now offers the page itself, named after its title. When a page has files, the page is first in the list, unticked. Pages are read with your browser login, so a course page isn't mistaken for the login page.
- If a link that ends in a file name opens a download page, anydl now also looks for that file on the page when the download starts.

## 0.1.6 (2026-12-20)

- **Files that failed with "407", such as Moodle course files, are tried again.** Some sites refuse anydl's first small test request but allow a normal download. anydl now makes one normal request with the same login before it gives up.
- **If your Moodle login has expired, Chrome keeps the download.** anydl checks the course file first, and doesn't take it if the site sends a login page or a file of another size.
- A 407 message no longer tells you to log in. It says whether a network proxy needs a login or the site refused the file.

## 0.1.5 (2026-12-20)

- **Open folder** now selects the downloaded file when its name or folder has a space in it.

## 0.1.4 (2026-12-20)

The first release after 0.1.1. Versions 0.1.2 and 0.1.3 were test builds and were not published.

### Media tools are no longer in the installer
- **The installer is much smaller, and yt-dlp, FFmpeg, Deno and gallery-dl are downloaded only when you need them.** anydl lists them with their licenses and sizes, and after you click **Install** gets them from their official release pages. Each file is checked against a fixed SHA-256 before it is used. Stopped downloads continue where they were.
- Updating from 0.1.1: tools that are still on your PC keep working. If the old version is uninstalled first, anydl asks to install them again when you open a video link.
- Options → Media tools shows what is installed. `anydl --install-tools` does the same on the command line.
- If yt-dlp comes from your own PATH, anydl uses it but no longer updates it.

### Privacy
- **First-start questions.** Watching the clipboard, starting with Windows and opening a router port for torrents (UPnP) are now off until you turn them on. UPnP used to be always on. On the command line it is now `--upnp`.
- New [PRIVACY.md](PRIVACY.md) and [SECURITY.md](SECURITY.md).

### Licenses
- Corrected the license of the packaged yt-dlp program (GPL-3.0-or-later, not the Unlicense), and added exact source links for everything 0.1.0 and 0.1.1 contained. See [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
- Added the license text of every Rust library, in `licenses/rust.html`.

### Browser downloads
- **Chrome's "Save As" window no longer opens for downloads anydl takes.** The extension now steps in before Chrome picks a name. When anydl isn't running, Chrome carries on as usual.
- **Download File Info opens at once.** The name and size come from Chrome, so anydl doesn't ask the server first. You can change the name, folder and category before it starts.
- **You don't lose a download that fails at the start.** Chrome keeps its copy on hold until anydl receives data, and continues it if anydl can't get the file.
- Downloads started by sending a form stay in the browser, so a form is never sent twice.
- The popup shows whether the app and the extension have the same version. A newer extension from the installer is loaded at the next browser start.
- Requests you haven't answered yet are under **Browser requests** at the bottom of the window.

### YouTube
- The download button on a video opens a list of qualities and audio formats, with estimated sizes.

### Progress window
- **Cancel download** stops the download and deletes the partial file. It asks first above 10 MB.
- **Pause and Resume also work when the server only sends the whole file,** as long as anydl stays open and the server keeps the connection.
- When a file can't be resumed or has no size, the window says why and shows what the server answered.
- A download of unknown size no longer says "0%" and "Finished" while data is still arriving, and the speed shown is the current one, not the average.
- When a server can only send the whole file, anydl reads the first answer instead of connecting a second time, which saves seconds on far-away servers.

### Logins just work
- **Sites you are signed in to in the browser no longer need anything extra.** The extension now passes the login of the download link and its page by default, so course files, for example from Moodle, download straight away. 0.1.1 had this switched off. It is still encrypted, sent only to anydl on your PC and used only for the site it belongs to, and you can turn it off in the popup.
- Your login is used under your browser's own name, because some sites end a session that seems to change browser. Sites that only give files to registered visitors (they answered "403 Forbidden") work too.
- The command line's `--cookies` file now also applies to ordinary files, not only to video sites.
- A site that still needs a login (401 or 407) now says so in plain words. 0.1.1 showed "407 Proxy Authentication Required".

### Security and reliability review

Security and reliability fixes from an engineering review. Each fix has a regression test that fails on 0.1.1. Details are in [REVIEW-0.1.2.md](docs/development/review-0.1.2.md).

### Security
- **Login credentials never follow a refreshed link to another server.** When a signed link expired, 0.1.1 fetched a new one and kept sending the old Cookie and Authorization headers, even if the new link pointed to another host or port. Each connection now holds its link and the headers allowed for that link as one value, and worker connections no longer follow redirects on their own.
- **Cookies are scoped per request (RFC 6265).** Browser cookies used to be flattened into one Cookie header for the first URL and sent with every redirect and range request. Each request now gets only the cookies that match its host, path and scheme, and expired cookies stop being sent mid-download. yt-dlp's per-format cookies keep their domain and path too.
- **Torrents can't write outside the download folder.** The torrent library rejects `..` but accepts a Windows drive letter such as `C:` as a file name part. anydl now refuses torrents with drive letters, device names (`CON`, `NUL`…), alternate data streams or reserved characters in their file names.
- Direct downloads keep browser cookies in memory only. A temporary plaintext cookie file is written only for yt-dlp and gallery-dl, which can't read them any other way.

### Fixed
- **Resume continues only the same file.** A partial file is reused only when the final URL is the same, or differs only in signature parameters (AWS, Google Cloud, Azure, CloudFront, GitHub) and the server sends the same strong ETag. 0.1.1 could join bytes from a different file at the same permanent link.
- **A refresh mid-download must be the same resource:** same size, same strong validator, and the same URL up to its signature.
- **Deleting a download removes only its own files.** Each job now records a random owner id in its sidecar and the exact name the engine reserved, so deletion no longer guesses from `(1)`…`(20)` suffixes. Two jobs with the same link no longer delete each other's partial files. Jobs from 0.1.1 keep working; their partials are adopted on the next start.
- **Deleting a torrent removes only the torrent's files.** 0.1.1 removed the whole folder with everything in it. Folders are removed only once empty.
- **A new torrent never overwrites existing files (desktop app).** If a file or folder of the same name is already there, anydl stops and says so. Resuming a torrent continues its own files. The command line still continues existing files, because re-running it is how it resumes.
- **Damaged downloads or settings files are never lost.** The damaged file is renamed (or copied, if renaming fails) before anything is written, the last good copy (`*.json.bak`) is restored, and if the file can't be preserved the app runs without saving over it. Files from a newer anydl open read-only. Duplicate download ids are repaired. Cookie files are kept when the list had to be recovered.
- **Startup warnings are no longer missed.** The window asks for them when it is ready instead of a timed message.
- **One damaged browser request no longer blocks the others.** It is set aside as `.bad` and removed after a week.
- **Reserved names ignore case on Windows,** so two downloads can't both claim `File.zip` and `file.zip`.

### Faster
- **Short downloads finish sooner.** Workers wake the controller as soon as they finish, instead of the controller noticing on its next 500 ms tick. See the benchmark numbers in [REVIEW-0.1.2.md](docs/development/review-0.1.2.md).
- **A hard kill loses less.** Received data is written at least once a second and progress is checkpointed every second while data arrives (before: every 1 MiB per connection and every 4 s).

### Changed
- One version number: `engine/Cargo.toml`. The app takes it from its own `Cargo.toml`, a test keeps the app, engine and extension versions equal, and `tauri.conf.json` no longer has a copy. The About box reads it from the app.
- New guides in [docs](docs/getting-started.md).
- New local benchmark harness: `node bench/local.cjs`.

## 0.1.1

Browser extension pairing with encrypted handover, safer resume, and recovery fixes. See the GitHub release.

## 0.1.0

First release.
