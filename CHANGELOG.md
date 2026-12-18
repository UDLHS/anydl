# Changelog

## 0.1.2 (unreleased)

Security and reliability fixes from an engineering review. Each fix has a regression test that fails on 0.1.1. Details are in [REVIEW-0.1.2.md](REVIEW-0.1.2.md).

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
- **Short downloads finish sooner.** Workers wake the controller as soon as they finish, instead of the controller noticing on its next 500 ms tick. See the benchmark numbers in [REVIEW-0.1.2.md](REVIEW-0.1.2.md).
- **A hard kill loses less.** Received data is written at least once a second and progress is checkpointed every second while data arrives (before: every 1 MiB per connection and every 4 s).

### Changed
- One version number: `engine/Cargo.toml`. The app takes it from its own `Cargo.toml`, a test keeps the app, engine and extension versions equal, and `tauri.conf.json` no longer has a copy. The About box reads it from the app.
- New local benchmark harness: `node bench/local.cjs`.

## 0.1.1

Browser extension pairing with encrypted handover, safer resume, and recovery fixes. See the GitHub release.

## 0.1.0

First release.
