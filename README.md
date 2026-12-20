# anydl

A free, open-source download manager for Windows, built with Rust and Tauri. It downloads files over several connections at once, resumes after interruptions, and handles torrents, videos and playlists, image galleries, lists of links and whole folders of files on a site. A browser extension hands downloads over to it.

## Install

Download the installer from [Releases](https://github.com/UDLHS/anydl/releases). It is for 64-bit Windows 10 and 11 and installs for your user only. The installer isn't code-signed yet, so check its SHA-256 against the one on the release page:

```powershell
Get-FileHash .\anydl_0.1.2_x64-setup.exe
```

Files and torrents work right away. The first time you open a video or gallery link, anydl offers to download the programs it needs for that (yt-dlp, FFmpeg, Deno, gallery-dl) from their official release pages.

anydl has no ads, accounts or telemetry. See [PRIVACY.md](PRIVACY.md).

## What's in here

| Folder | What it is |
|---|---|
| [`engine/`](engine/) | Rust download engine and `anydl` command-line tool. Multi-connection downloads with adaptive connection counts, resume, mirrors, SHA-256 checks, media through yt-dlp, torrents through librqbit, and a site grabber. |
| [`app/`](app/) | Tauri v2 desktop app with a classic download-manager layout, a queue, a clipboard watcher, the tray, a browser bridge, and an NSIS installer. |
| [`extension/`](extension/) | Chrome MV3 extension. It puts a download button on videos and hands over downloads and magnet links. |
| [`bench/`](bench/) | Speed benchmarks against curl, aria2 and IDM. |
| [`RESEARCH.md`](RESEARCH.md) | Research notes and the roadmap. |

## Build

You need the Rust toolchain and Node.js (for the Tauri CLI).

```powershell
cd engine; cargo build --release        # command-line tool
cd app; npx @tauri-apps/cli@2 build --bundles nsis   # desktop app and installer
```

To use video links from a source build, run `anydl --install-tools` once, or put the programs in a `tools/` folder next to `engine/` and `app/`. See [CONTRIBUTING.md](CONTRIBUTING.md) for the tests.

## Browser setup

Update the desktop app and unpacked extension together. Open **Help → Browser extension** in anydl and paste the private code into **Pair with desktop app** in the extension popup. Files from sites you are signed in to in the browser download without signing in again; you can turn that off in the popup. See the [desktop guide](app/README.md) for installation and handover recovery.

## Responsible use

anydl is a general-purpose download manager. Download only content you own, content that is freely licensed, or content you otherwise have the right to save, and respect each site's terms. anydl doesn't break DRM: Netflix, Spotify and other Widevine-protected services are out of scope, and DRM-protected media is refused.

anydl is an independent project, not affiliated with or endorsed by any site or product named in this repository. Internet Download Manager (IDM) is a trademark of Tonec Inc. It's named here only as a comparison point in the benchmarks and research notes.

## License

[MIT](LICENSE). The libraries inside anydl and the separate media tools keep their own licenses; see [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

Found a security problem? See [SECURITY.md](SECURITY.md).
