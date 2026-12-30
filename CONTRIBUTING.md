# Contributing

Bug reports, ideas and pull requests are welcome. You don't need to know the whole project: most changes touch only one of its parts.

- **Found a bug or have an idea?** [Open an issue](https://github.com/UDLHS/anydl/issues/new/choose).
- **Found a security problem?** Follow [SECURITY.md](SECURITY.md). Don't open a public issue with the details.
- **Planning a large change?** Open an issue first, so we can agree on it before you spend the time.

anydl won't accept features that break DRM or other copy protection.

## Find your way around

| Part | Language | Start reading |
|---|---|---|
| [`engine/`](engine/): downloads, videos, torrents, command line | Rust | [engine/README.md](engine/README.md) |
| [`app/`](app/): the Windows app | Rust (Tauri 2), plain JavaScript | [app/README.md](app/README.md) |
| [`extension/`](extension/): the browser extension | Plain JavaScript | [app/README.md](app/README.md#the-browser-extension) |
| [`mobile/`](mobile/): the Android app | Kotlin, Rust, Python | [mobile/README.md](mobile/README.md) |
| [`tests/`](tests/): extension, window and crash recovery tests | JavaScript | [Tests](#tests) |

[Architecture](docs/development/architecture.md) shows how the parts work together, and the rules that a change must not break.

## Set up

Fork the repository, clone your fork, and install what your part needs:

| To work on | You need |
|---|---|
| Engine or Windows app | Windows 10 or 11, the [Rust toolchain](https://rustup.rs) with the Visual Studio C++ build tools it asks for, and Node.js 20 or newer |
| Extension only | Chrome, Edge or Brave, Node.js 20 or newer, and an installed anydl |
| Android app | The Rust toolchain, Android Studio and Python 3.13. See [Build the Android app](mobile/README.md#build) |

The first build of the Windows app can take 15 minutes or more, because every library is compiled. Later ones are much faster.

### Engine

```powershell
cd engine
cargo run --release -- --info https://example.com/file.zip
```

Video sites need yt-dlp, FFmpeg, Deno and gallery-dl. An installed anydl may have them already. Otherwise run `cargo run --release -- --install-tools`.

### Windows app

**Quit an installed anydl first** (right-click its tray icon, then **Exit**). Otherwise your build only brings the installed window to the front and closes.

```powershell
cd app/src-tauri
cargo run --release
```

Your build uses the same download list and settings as the installed app. To keep them apart, see [Run beside your own anydl](app/README.md#run-beside-your-own-anydl).

### Extension

Load the repository's `extension` folder with **Load unpacked** and pair it, as in [Browser extension](docs/browser-extension.md). The extension and the app must have the same version, so use an app built from the same code. After a change, click the reload icon on the anydl card in `chrome://extensions` and refresh the page you are testing.

## Tests

Run the ones for the part you changed, from the top of the repository. If you changed the engine, run them all, because both apps use it.

| Part | Command | On GitHub too |
|---|---|---|
| Engine | `cargo test --release --locked --manifest-path engine/Cargo.toml` | Yes |
| Windows app | `cargo test --locked --manifest-path app/src-tauri/Cargo.toml` | Yes |
| Extension and window | `node --test tests/content.cjs tests/handoff.cjs tests/players.cjs tests/progress.cjs tests/youtube.cjs` | Yes |
| Crash recovery | `cargo build --release --locked --manifest-path engine/Cargo.toml`, then `node --test tests/recovery.cjs` | Yes |
| Android download list | `cargo test --locked --manifest-path mobile/core/Cargo.toml` | Yes |
| Android video lookup and yt-dlp updates | `python -m unittest discover mobile/android/tests` ([needs two packages](mobile/README.md#tests)) | No |

GitHub doesn't build the installer or the Android app. If your change could affect them, build them yourself and say so in the pull request.

The tests use small local servers, so they need no internet. Tests must never download copyrighted material. If you try something by hand, use Linux images or openly licensed videos.

## Make the change

- Start a branch from `main`, such as `fix/resume-after-sleep` or `feature/subtitles`.
- Keep a pull request to one subject. A small one is reviewed sooner.
- Add a test that fails without your change, where that is possible.
- Keep to the style of the code around your change. **Don't run `cargo fmt`:** the code isn't formatted with it, and your change would be lost among the others.
- If users will notice the change, update the guide that describes it. The guides are in [`docs/`](docs/), and the Android steps are in the [README](README.md#android-walkthrough).
- Don't raise version numbers. That happens [when a release is made](docs/development/releasing.md).

### Commit messages

They follow [Conventional Commits](https://www.conventionalcommits.org): a type, sometimes the part in brackets, and what the commit does.

```
fix: download files a site labels as web pages
feat(mobile): find videos on pages yt-dlp doesn't know
docs: add user guides and tidy the repository pages
```

The types in use are `feat`, `fix`, `perf`, `docs`, `test`, `build`, `ci` and `chore`. The parts are `engine`, `cli`, `app`, `extension` and `mobile`. If the reason isn't obvious, explain it below the first line.

### New libraries

Each library makes the download bigger and brings its own license, so say in the pull request why it is needed. GPL code can't go inside anydl, which is MIT. That is why yt-dlp's program, FFmpeg and gallery-dl are separate downloads on Windows.

After you add or update a Rust library, write the license lists again with [cargo-about](https://github.com/EmbarkStudios/cargo-about). The commands are at the top of these files:

- [licenses/about.toml](licenses/about.toml) for the Windows app
- [mobile/android/about.toml](mobile/android/about.toml) for the Android app

The engine is in both. For Kotlin and Python libraries, use [mobile/android/licenses.py](mobile/android/licenses.py).

## Open the pull request

1. Push the branch to your fork and open a pull request into `main`.
2. Say what was wrong or missing, what you changed, and how you tested it. Also say what you **didn't** test.
3. Wait for the checks. They take about 10 minutes. If one fails, open it to see the message, and push a fix to the same branch.

Don't put cookies, pairing codes, private links or screenshots with personal file names in issues, tests or pull requests.

## Your work and its license

By contributing, you agree that your work is released under the project's [MIT License](LICENSE). Only submit code, icons and text you have the right to give away. You are responsible for code written with AI tools: read it, understand it and test it.
