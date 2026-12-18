# Third-party software

anydl's own code is under the MIT License (see [LICENSE](LICENSE)).

The Windows installer also contains the separate programs below, unchanged, in its `tools` folder. anydl runs them as separate programs and doesn't link to them. Each one stays under its own license, and its source code is available at the address listed.

| Program | Version shipped | License | Source |
|---|---|---|---|
| [yt-dlp](https://github.com/yt-dlp/yt-dlp) | 2026.12.12 (updates itself) | The Unlicense (public domain) | https://github.com/yt-dlp/yt-dlp |
| [gallery-dl](https://github.com/mikf/gallery-dl) | 1.33.0-dev (2026.12.17) | GNU GPL v2 | https://github.com/mikf/gallery-dl (Windows build from https://github.com/gdl-org/builds) |
| [Deno](https://deno.com) | 2.9.9 | MIT | https://github.com/denoland/deno |
| [FFmpeg](https://ffmpeg.org) (ffmpeg, ffprobe and libraries) | N-130073-g2a475454f8 (2026-12-16) | GNU GPL v3 (built with `--enable-gpl --enable-version3`) | https://github.com/FFmpeg/FFmpeg at commit 2a475454f8. Windows build from https://github.com/BtbN/FFmpeg-Builds |

The full license texts are at the links above. On request, we will provide the corresponding source code of the GPL programs we distributed for three years from the date of distribution. Please open an issue on this repository to ask.

## Rust and JavaScript libraries

The engine and the app are built on open-source libraries, among them Tauri, tokio, reqwest, librqbit, serde and clap, under MIT, Apache-2.0 or similar permissive licenses. The full list is in `engine/Cargo.lock` and `app/src-tauri/Cargo.lock`. You can print every license with [`cargo about`](https://github.com/EmbarkStudios/cargo-about) or `cargo license`.
