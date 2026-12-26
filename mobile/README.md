# anydl for Android

The mobile version of anydl: share a link from any app, pick a quality, and it downloads in the background. It isn't released yet; you have to build it.

The research behind it is in [mobile-research.md](../docs/development/mobile-research.md).

## Decisions

| Question | Decision | Why |
|---|---|---|
| New repository or this one? | **This one, in `mobile/`** | Phone and PC use the same Rust engine. In one place, a fix reaches both |
| Licence | **MIT**, from the [LICENSE](../LICENSE) at the top of the repository | Same as the desktop app. No GPL code goes inside the app |
| Which phones? | **Android 11 or newer, 64-bit ARM.** No iPhone for now | Apple bans video saving, and stops torrents in the background |
| Screens | Kotlin, native Android | The desktop window is made for a mouse |
| Downloads, torrents, Site Grabber | The existing Rust [`engine/`](../engine/) | It already builds for Android |
| Social media and videos | yt-dlp with `curl_cffi`, through [Chaquopy](https://chaquo.com/chaquopy/) | See [Social media](#social-media) |
| Publishing | GitHub releases, then F-Droid | Google Play doesn't allow YouTube downloads |
| Releases | Own version numbers, with tags like `mobile-v0.1.0` | The phone app can be released without a new desktop version. Never mark one as GitHub's "latest" release, because the desktop download link points there |

If the mobile version ever needs its own repository, this folder can be split out with its history.

## Same features as the desktop

| Feature | On the phone | Version |
|---|---|---|
| Download from a link | Paste it, or use Share in any app | 1 |
| Several connections, safe resume, queue, speed limit | Same engine | 1 |
| YouTube, TikTok, Instagram, Facebook, X and other video sites | yt-dlp | 1 |
| Choice of quality, M4A | Same choices | 1 |
| Torrents and magnet links, with a choice of files | Same engine. Opens from the browser too | 1 |
| Files from sites that need a login | Sign in once inside anydl's own browser | 2 |
| MP3 | Needs an MP3 encoder in the app | 2 |
| Photo posts and galleries | See below | 2 |
| Playlists and profiles | yt-dlp | 2 |
| Site Grabber, web page as `.html` | Same engine | 3 |
| Browser extension | Replaced by Share and the built-in browser | 1 and 2 |

## Social media

**TikTok, Instagram and Dailymotion** can refuse programs that don't look like a real browser. yt-dlp solves this with `curl_cffi`. Seal, a popular Android app, ships without it, and its users report failures on [Instagram](https://github.com/JunkFood02/Seal/issues/2566) and [TikTok](https://github.com/JunkFood02/Seal/issues/2487). `curl_cffi` now has official Android builds, so the app includes it.

| Site | Videos | Photos |
|---|---|---|
| TikTok | yt-dlp with `curl_cffi` | Our own lookup |
| Instagram | yt-dlp with `curl_cffi`. Some posts need a login | Need separate support |
| Facebook, X, Reddit, Pinterest | yt-dlp. Some posts need a login | Need separate support |
| Snapchat Spotlight, LinkedIn, Bluesky, Dailymotion | yt-dlp | |
| Threads | **Not supported** by yt-dlp 2026.12.12 or gallery-dl 1.32.23 | Not supported |

Private posts work only for an account that can see them. These sites change often, so yt-dlp [updates itself](#updating-yt-dlp) inside the app.

**Photos:** the desktop app uses gallery-dl, which is GPL-2.0. It must not be packed into an MIT app. The plan is to write our own small photo lookup for TikTok and Instagram first.

## The app

| Folder | What it is |
|---|---|
| [`core/`](core/) | Rust: the download list, and the bridge between Kotlin and the engine |
| [`android/`](android/) | Kotlin and Compose: the screens, the share sheet, the background service, and joining video with sound |
| [`lab/`](lab/) | A clickable demo of the design. The app follows it; it downloads nothing |

What it does:

- **Share** from another app opens a small sheet over it. Magnet links and `.torrent` files open it too. A copied link is offered when anydl opens.
- Choice of video quality or sound only (M4A), pictures of a TikTok post, or files of a torrent. The last quality is remembered.
- Pause, resume, open and share. Downloads continue with the screen off and after a restart.
- **Remove** asks: from anydl only (the file stays), or the file too. Both have Undo.
- **Sign-ins** for Facebook, Instagram, X, TikTok and any other site, in a browser inside anydl. See [Sign-ins](#sign-ins).
- **Player** for videos and music (Media3), with subtitle files that lie beside the video. Music goes on with the screen off. Or choose the phone's own player in Settings.
- Settings: quality, player, Wi-Fi only, speed limit, downloads at once, connections, sign-ins, battery, notifications, copied links, theme, clear the list.
- "Only on Wi-Fi" for everything, or for one download.
- Files go to `Download/anydl`.

What it can't do yet:

- Videos that a site sends in small pieces (HLS and DASH), such as Dailymotion.
- More than 1080p on YouTube, and MP3.
- Continuing a video after its link has expired. Share it again.
- Playlists, and photos outside TikTok.
- YouTube videos that need a sign-in: Google doesn't allow signing in inside other apps. "Continue with Google" on other sites fails for the same reason.
- Save to another folder.

### Sign-ins

- The password goes from the web page to the site. anydl doesn't read it.
- Android's web view keeps the session. anydl saves only the site's address, and gives the engine and yt-dlp the cookies in memory. They go only to the site they came from, and are never written into the download list.
- Signing out clears that site's cookies. After the last sign-out, all cookies are cleared.
- A site can limit an account that is used with download tools.
- `res/xml/network.xml` allows plain http. Without it, rustls-platform-verifier's own file forbids it for the web view.

### Updating yt-dlp

- Once a day, anydl asks PyPI for the newest release. That costs about 1 kB on most days, and 3 MB when there is one. With "Only on Wi-Fi" on, it waits for Wi-Fi.
- If a site gives an unknown error, anydl looks for an update at once and tries the link again.
- A release is used only if its SHA-256 is the one PyPI gives, it starts, and it works with our TikTok code and `curl_cffi`. Otherwise the version before it stays, and that release isn't tried again. A release that crashes the app twice is dropped too.
- The built-in version is always there. A new anydl with a newer yt-dlp inside replaces the downloaded one.
- Only yt-dlp updates like this. `curl_cffi`, `yt-dlp-ejs` and the rest come with anydl. If a new yt-dlp needs a newer `curl_cffi`, anydl needs a release.
- The code is in [`updates.py`](android/app/src/main/python/updates.py). Settings shows the version under "Video site support".

Checked on a TECNO POVA 5 (Android 14):

| What | Result |
|---|---|
| File: pause, resume, screen off, app killed halfway, 1 GB | Works; the files are identical to the originals |
| Phone in deep sleep (forced, over a minute) | Keeps downloading; Android doesn't block it |
| YouTube, TikTok video and photo post | Downloaded |
| X, Instagram | Found with their qualities; not downloaded |
| Facebook | The one tried needs a login; the app says so |
| Sign-in, on a test site: protected file, after a restart, signing out | Works; the file is identical |
| Login pages of Facebook, Instagram, X and TikTok | Open. Nobody has signed in to them yet |
| Player: video, Sinhala subtitles, music in the background | Works. For AC-3 sound it offers another player |
| yt-dlp updating from 2026.12.6 to 2026.12.12, then YouTube and TikTok | Works in under 9 seconds; lookups are as fast as before |
| Speed limit of 1 MB/s | 21 MB in about 22 seconds |
| Torrent, 680 MB from one PC over USB | Whole, with a pause; all files identical |
| Both kinds of Remove, Clear, and Undo | Only the download's own files go |

The app ID is still `io.github.udlhs.anydl.test`. Pick the real one before the first release: it can't be changed later.

You need Android Studio with SDK 36 and NDK 28.2.13676358, Python 3.13, and Rust with the Android target:

```powershell
rustup target add aarch64-linux-android
```

Then open `mobile/android` in Android Studio and press Run, or:

```powershell
cd mobile/android
./gradlew.bat :app:assembleDebug
```

The download list has its own tests, which run on the PC:

```powershell
cd mobile/core
cargo test
```

So does the yt-dlp update, with a pretend PyPI. It needs Python 3.13 with yt-dlp and curl_cffi:

```powershell
pip install yt-dlp curl_cffi==0.16.1
python -m unittest discover mobile/android/tests
```

## Testing on a phone

With USB debugging on, `adb reverse tcp:PORT tcp:PORT` lets the phone download from this PC without using its data. To share a folder as a torrent:

```powershell
cd mobile/core
$env:ANYDL_SHARE = "C:\some\folder"
cargo test --test jobs share_with -- --ignored --nocapture
```

It prints two ports. Run `adb reverse` for both, then open the printed link in anydl.

## Next steps

1. On a real phone: a whole public torrent on Wi-Fi, and several hours with the screen off.
2. Videos sent in small pieces.
3. A JavaScript runtime (QuickJS) for YouTube. 1080p was found without one, but yt-dlp warns that this is going away.
4. Sign in to a real site, such as a university or Facebook, and download something private.
