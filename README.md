# anydl

A free, open-source download manager for Windows. It downloads files over several connections at once, continues after interruptions, and handles videos, playlists, torrents, image galleries and whole folders of files on a website. A browser extension hands your downloads over to it.

![The anydl window](docs/images/main-window.png)

## Get started

1. **[Download the installer](https://github.com/UDLHS/anydl/releases/latest)** (64-bit Windows 10 or 11) and run it.
2. **[Set up the browser extension](docs/browser-extension.md)** for Chrome, Edge or Brave. It takes about two minutes.
3. Click any download in your browser. It opens in anydl.

The installer isn't code-signed yet. [Getting started](docs/getting-started.md) shows how to check it and what Windows may ask.

## Guides

| Guide | What it covers |
|---|---|
| [Getting started](docs/getting-started.md) | Installing, first start, updating, uninstalling |
| [Browser extension](docs/browser-extension.md) | Setting it up, pairing, settings, updating |
| [User guide](docs/user-guide.md) | Downloads, videos, torrents, Site Grabber, queue, options |
| [Troubleshooting](docs/troubleshooting.md) | Slow downloads, logins, Resume, videos |
| [Changelog](CHANGELOG.md) | What changed in each version |

## What it does

- **Several connections per file**, as many as actually help. One connection when the server allows no more.
- **Safe resume.** It continues only when the server confirms it is still the same file.
- **Videos, music and playlists** from many sites, with a choice of quality, or MP3 and M4A.
- **Torrents and magnet links,** with a choice of files.
- **Site Grabber** collects every PDF, image or other file type from a website.
- **Your browser logins work,** so files from sites you are signed in to just download.
- **No ads, accounts or telemetry.** See [PRIVACY.md](PRIVACY.md).

## For developers

| Folder | What it is |
|---|---|
| [`engine/`](engine/) | Download engine and command-line tool, in Rust |
| [`app/`](app/) | Desktop app, built with Tauri 2 |
| [`extension/`](extension/) | Browser extension (Manifest V3) |
| [`mobile/`](mobile/) | Android app, with [its own releases](https://github.com/UDLHS/anydl/releases?q=mobile) |
| [`tests/`](tests/) | Browser handover and crash recovery tests |
| [`bench/`](bench/) | Speed comparisons with curl, aria2 and IDM |
| [`docs/development/`](docs/development/) | Research notes and the 0.1.2 engineering review |

You need the Rust toolchain and Node.js:

```powershell
cd app
npx @tauri-apps/cli@2 build --bundles nsis
```

[CONTRIBUTING.md](CONTRIBUTING.md) covers the tests and pull requests, and [VERIFICATION.md](VERIFICATION.md) lists what has been tested and what hasn't.

## Responsible use

anydl is a general-purpose download manager. Download only content you own, content that is freely licensed, or content you otherwise have the right to save, and respect each site's terms. anydl doesn't break DRM: Netflix, Spotify and other protected services are out of scope, and DRM-protected media is refused.

anydl is an independent project, not affiliated with or endorsed by any site or product named in this repository. Internet Download Manager (IDM) is a trademark of Tonec Inc. It's named here only as a comparison point in the benchmarks and research notes.

## License

[MIT](LICENSE). The libraries inside anydl and the separate media tools keep their own licenses; see [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

Found a security problem? See [SECURITY.md](SECURITY.md).
