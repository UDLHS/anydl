# Contributing

Bug reports, ideas and pull requests are welcome.

## Set up

You need Windows 10 or 11, the [Rust toolchain](https://rustup.rs) and Node.js 20 or newer.

```powershell
cd engine
cargo run --release -- --install-tools   # yt-dlp, FFmpeg, Deno, gallery-dl (optional)
cd ../app
npx @tauri-apps/cli@2 build --bundles nsis
```

## Before you open a pull request

```powershell
cd engine; cargo test --release
cargo build --release
cd ../app/src-tauri; cargo test
cd ../..; node --test tests/handoff.cjs tests/progress.cjs tests/youtube.cjs tests/recovery.cjs
```

- Add a test that fails without your change, where that is possible.
- Keep to the style of the code around your change. The code isn't formatted with `cargo fmt`.
- If you add or update a Rust library, rebuild the license list. The command is at the top of [licenses/about.toml](licenses/about.toml).
- Tests must not download copyrighted material. Use local servers, Linux images or openly licensed videos.
- Only submit code, icons and text you have the right to give away. You are responsible for code written with AI tools: read it, understand it and test it.

By contributing, you agree that your work is released under the project's [MIT License](LICENSE).

anydl won't accept features that break DRM or other copy protection.

Security problems go through [SECURITY.md](SECURITY.md), not public issues.
