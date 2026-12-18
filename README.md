# anydl

A fast download manager for Windows that takes any link: files, videos, playlists, images, torrents and whole sites.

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

The installer packs in yt-dlp, gallery-dl, Deno and ffmpeg from a `tools/` folder next to `engine/` and `app/`. That folder isn't in this repository; download those programs into it before building.

## Browser setup

Update the desktop app and unpacked extension together. Open **Help → Browser extension** in anydl and paste the private code into **Pair with desktop app** in the extension popup. Login cookies are opt-in. See the [desktop guide](app/README.md) for installation and handover recovery.

## Responsible use

anydl is a general-purpose download manager. Download only content you own, content that is freely licensed, or content you otherwise have the right to save, and respect each site's terms. anydl doesn't break DRM: Netflix, Spotify and other Widevine-protected services are out of scope, and DRM-protected media is refused.

anydl is an independent project, not affiliated with or endorsed by any site or product named in this repository. Internet Download Manager (IDM) is a trademark of Tonec Inc. It's named here only as a comparison point in the benchmarks and research notes.

## License

[MIT](LICENSE). The installer also ships yt-dlp, gallery-dl, Deno and FFmpeg, each under its own license; see [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
