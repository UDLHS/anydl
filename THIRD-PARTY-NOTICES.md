# Third-party software

anydl's own code is under the MIT License (see [LICENSE](LICENSE)).

## Inside the Android app

Settings, Licences shows everything in it. The same lists are in [mobile/android/licenses/](mobile/android/licenses/).

## Inside the installer

The app is built on open-source Rust libraries, among them Tauri, tokio, reqwest, librqbit, serde and clap. Every library, its version, its license text and a link to its source code are listed in [licenses/rust.html](licenses/rust.html), which is also installed in anydl's `licenses` folder.

A few of these libraries are under the Mozilla Public License 2.0. anydl uses them unchanged. Their source code is available at the links in that list.

The installer also contains `WebView2Loader.dll` from Microsoft's WebView2 SDK (BSD-3-Clause, https://www.nuget.org/packages/Microsoft.Web.WebView2).

## Not inside the installer: media tools

From version 0.1.2, the anydl installer contains none of the programs below. When you choose to install them, anydl downloads them from their own projects' release pages and checks their SHA-256. anydl runs them as separate programs and doesn't link to them. Each one stays under its own license.

| Program | Version | License of the program you get | Downloaded from |
|---|---|---|---|
| [yt-dlp](https://github.com/yt-dlp/yt-dlp) | 2026.12.12, then updates itself | [GPL-3.0-or-later](https://github.com/yt-dlp/yt-dlp/blob/2026.12.12/README.md#license). yt-dlp's source code is public domain (Unlicense), but the packaged `.exe` includes GPL parts. | [yt-dlp releases](https://github.com/yt-dlp/yt-dlp/releases/tag/2026.12.12) |
| [FFmpeg](https://ffmpeg.org) | 9.1, build of 2026-11-30 | [LGPL-3.0-or-later](https://www.ffmpeg.org/legal.html) | [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds/releases/tag/autobuild-2026-11-30-12-45) |
| [Deno](https://deno.com) | 2.9.9 | [MIT](https://github.com/denoland/deno/blob/v2.9.9/LICENSE.md) | [Deno releases](https://github.com/denoland/deno/releases/tag/v2.9.9) |
| [gallery-dl](https://github.com/mikf/gallery-dl) | build of 2026-12-17 | [GPL-2.0](https://github.com/mikf/gallery-dl/blob/master/LICENSE) | [gdl-org/builds](https://github.com/gdl-org/builds/releases/tag/2026.12.17) |

The exact addresses and checksums are in [engine/src/toolkit.rs](engine/src/toolkit.rs).

## Versions 0.1.0 and 0.1.1

The installers of these two versions did contain the programs, unchanged. Their notices named the wrong license for yt-dlp: the packaged `yt-dlp.exe` is under **GPL-3.0-or-later**, not the Unlicense. This is what they contained and where the matching source code is:

| Program in the installer | License | Source code |
|---|---|---|
| yt-dlp 2026.12.12 | GPL-3.0-or-later | [yt-dlp at tag 2026.12.12](https://github.com/yt-dlp/yt-dlp/tree/2026.12.12), [its third-party licenses](https://github.com/yt-dlp/yt-dlp/blob/2026.12.12/THIRD_PARTY_LICENSES.txt) |
| gallery-dl 1.33.0-dev (2026.12.17) | GPL-2.0 | [gallery-dl at commit 98cc92e746](https://codeberg.org/mikf/gallery-dl/commit/98cc92e74632d652a5357d2006c2759c2cd73471), [build scripts at tag 2026.12.17](https://github.com/gdl-org/builds/tree/2026.12.17) |
| Deno 2.9.9 | MIT | [Deno at tag v2.9.9](https://github.com/denoland/deno/tree/v2.9.9) |
| FFmpeg N-130073-g2a475454f8 (2026-12-16) | GPL-3.0-or-later (built with `--enable-gpl --enable-version3`) | [FFmpeg at commit 2a475454f8](https://github.com/FFmpeg/FFmpeg/tree/2a475454f8), [build scripts at commit 0b392d468c](https://github.com/BtbN/FFmpeg-Builds/tree/0b392d468c422feddf541738819e53fcc5a857c4), which name the version of every library built in |

We will also provide the corresponding source code of the GPL programs in those two installers, free of charge, to anyone who asks, until at least 31 December 2029. Please [open an issue](https://github.com/UDLHS/anydl/issues) if a link above stops working or something is missing.
