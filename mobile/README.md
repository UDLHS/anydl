# anydl for Android

The mobile version of anydl: share a link from any app, pick a quality, and it downloads in the background.

**Using it?** Read the [Android walkthrough](../README.md#android-walkthrough). **Working on it?** Go to [Code map](#code-map), [Build](#build) and [Tests](#tests), and read [CONTRIBUTING.md](../CONTRIBUTING.md).

## Install

1. On the phone, download `anydl-mobile-….apk` from the [mobile releases](https://github.com/UDLHS/anydl/releases?q=mobile). It needs Android 11 or newer and a 64-bit ARM processor, which nearly every phone since 2018 has.
2. Open it. Android asks once whether your browser may install apps.

From 0.1.4 on, anydl [updates itself](#updating-anydl). From an older version, get the newer APK and open it. Your list and settings stay.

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

## Compared with the desktop

| Feature | On the phone | State |
|---|---|---|
| Download from a link | Paste it, or use Share in any app | Works |
| Several connections, safe resume, queue, speed limit | Same engine | Works |
| YouTube, TikTok, Instagram, Facebook, X and other video sites | yt-dlp | Works, with the limits [below](#social-media) |
| Choice of quality, M4A | Same choices | Works |
| Torrents and magnet links, with a choice of files | Same engine. Opens from the browser too | Works |
| Files from sites that need a login | Sign in once inside anydl's own browser | Works |
| Browser extension | Replaced by Share and the built-in browser | Works |
| Playlists, channels and profiles | yt-dlp. Tick the videos you want, up to 200 | Works |
| Photo posts and galleries | Our own lookup | TikTok only |
| MP3 | Needs an MP3 encoder in the app | Planned |
| Site Grabber, web page as `.html` | Same engine | Planned |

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

**Photos:** the desktop app uses gallery-dl, which is GPL-2.0. It must not be packed into an MIT app. anydl has its own small photo lookup instead. It covers TikTok, and Instagram is planned next.

## The app

| Folder | What it is |
|---|---|
| [`core/`](core/) | Rust: the download list, and the bridge between Kotlin and the engine |
| [`android/`](android/) | Kotlin and Compose: the screens, the share sheet, the background service, and joining video with sound |
| [`lab/`](lab/) | A clickable demo of the design. The app follows it; it downloads nothing |

What it does:

- **Share** from another app opens a small sheet over it. Magnet links and `.torrent` files open it too. A copied link is offered when anydl opens.
- Choice of video quality or sound only (M4A), videos of a playlist, pictures of a TikTok post, or files of a torrent. The last quality is remembered.
- Pause, resume, open and share. Downloads continue with the screen off and after a restart.
- **Remove** asks: from anydl only (the file stays), or the file too. Both have Undo.
- **Sign-ins** for Facebook, Instagram, X, TikTok and any other site, in a browser inside anydl. See [Sign-ins](#sign-ins).
- **Player** for videos and music (Media3), with subtitle files that lie beside the video. Music goes on with the screen off. Or choose the phone's own player in Settings.
- Settings: quality, player, Wi-Fi only, speed limit, downloads at once, connections, sign-ins, battery, notifications, copied links, theme, clear the list.
- "Only on Wi-Fi" for everything, or for one download.
- Files go to `Download/anydl`.

What it can't do yet:

- Live streams, before they have ended.
- More than 1080p on YouTube, and MP3.
- More than the first 200 videos of a playlist, and photos outside TikTok.
- YouTube videos that need a sign-in: Google doesn't allow signing in inside other apps. "Continue with Google" on other sites fails for the same reason.
- Save to another folder.

### Playlists

A link to a playlist, channel or profile opens a list with one quality for all. A YouTube Mix never ends, so it gives 25 videos.

- Each video becomes its own download, first in the state `finding` ([`jobs.rs`](core/src/jobs.rs)).
- The addresses a site hands out expire after some hours. So [`DownloadService.kt`](android/app/src/main/java/io/github/udlhs/anydl/DownloadService.kt) looks up each video only shortly before its turn, and tries three times before it gives up.
- A video that doesn't have the picked quality comes in the best one below it.

### Links that stop working

Video links expire, and YouTube's belong to one network, so going from mobile data to Wi-Fi ends them.

- YouTube can send single parts of a video to another of its servers. The engine follows only for the same version of the same format (`same_video` in [`meta.rs`](../engine/src/meta.rs)), and keeps what it has.
- Otherwise the job goes back to `finding` and the video is looked up again, three times at most. Parts that are finished stay.
- This can't help a video that only a page's own player could find. Share that page again.

### Videos in small pieces

Dailymotion, TED, Bluesky and many others send a video as hundreds of small files (HLS or DASH).

- [`pieces.rs`](core/src/pieces.rs) reads the playlist, fetches four pieces at once and writes them one after another. AES-128 is undone with the key the site hands to every player. Copy-protected video (DRM) is refused.
- A pause or a crash costs the pieces that were on their way, at most four.
- [`Muxer.kt`](android/app/src/main/java/io/github/udlhs/anydl/Muxer.kt) then makes one MP4 without re-encoding. It reads with Media3, because Android's own reader loses a picture at the end of every TS piece.
- The size is a guess until the end.
- A plain file is preferred when a site has both.

### Videos on other sites

yt-dlp knows many sites, but not all. When it finds nothing on a page:

- anydl opens the page in a web view out of sight, without sound, and presses play. It notes the addresses of videos the page and its frames load, for at most 25 seconds.
- [`lookup.py`](android/app/src/main/python/lookup.py) picks the most likely one: a list of all qualities first, then the longest stream, so ads lose. It is asked for with the same Referer and browser name the page used.
- If nothing plays by itself, "Look at the page" opens it in anydl's browser. Play the video there and tap **Download this page**.
- The code that watches is [`Played.kt`](android/app/src/main/java/io/github/udlhs/anydl/Played.kt). It sees addresses only, so a video whose address doesn't look like one (`.m3u8`, `.mpd`, `.mp4` and similar) is missed.
- Subtitles that the player loads separately are not saved.

### Sign-ins

- The password goes from the web page to the site. anydl doesn't read it.
- Android's web view keeps the session. anydl saves only the site's address, and gives the engine and yt-dlp the cookies in memory. They go only to the site they came from. The download list doesn't keep them, with one exception: yt-dlp may name cookies that a video's server needs, and an unfinished video keeps those in the app's private storage so that it can continue after a restart. They are removed when it finishes.
- Signing out clears that site's cookies. After the last sign-out, all cookies are cleared.
- A site can limit an account that is used with download tools.
- `res/xml/network.xml` allows plain http. Without it, rustls-platform-verifier's own file forbids it for the web view.

### Updating anydl

- Once a day, when anydl is opened, it reads the list of releases on GitHub and takes the newest `mobile-v…` one. The APK is downloaded only on Wi-Fi, unless the user taps **Update now**. After that tap it installs as soon as nothing downloads, also on screen. Android then closes anydl and doesn't let it reopen itself, so a notification does that.
- The APK must have the SHA-256 that GitHub gives, and Android refuses one that isn't signed with our key.
- The user allows it once, in Android's "Install unknown apps". From Android 12 on, updates then need no tap. They wait until anydl isn't on screen and nothing downloads, because Android ends the app when it replaces it.
- To test it, build with `-Panydl.releases=http://127.0.0.1:PORT/releases` and a lower version, and serve GitHub's JSON from the PC.

### Updating yt-dlp

- Once a day, anydl asks PyPI for the newest release. That costs about 1 kB on most days, and 3 MB when there is one. With "Only on Wi-Fi" on, it waits for Wi-Fi.
- If a site gives an unknown error, anydl looks for an update at once and tries the link again.
- A release is used only if its SHA-256 is the one PyPI gives, it starts, and it works with our TikTok code and `curl_cffi`. Otherwise the version before it stays, and that release isn't tried again. A release that crashes the app twice is dropped too.
- The built-in version is always there. A new anydl with a newer yt-dlp inside replaces the downloaded one.
- Only yt-dlp updates like this. `curl_cffi`, `yt-dlp-ejs` and the rest come with anydl. If a new yt-dlp needs a newer `curl_cffi`, anydl needs a release.
- The code is in [`updates.py`](android/app/src/main/python/updates.py). Settings shows the version under "Video site support".

### What was checked

On a TECNO POVA 5 (Android 14):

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
| Videos in pieces: TS, encrypted, MP4, DASH with separate sound, and a clock that restarts | Pictures and sound identical to the originals |
| The same, app killed halfway | Only the missing pieces were fetched; identical |
| Dailymotion, 288p | Downloaded |
| Unknown site with its player in a frame of another site (a test site) | Found in about 20 seconds, both qualities; the picture is identical |
| The same, but the player waits for a tap | Works from anydl's own browser |
| Speed limit of 1 MB/s | 21 MB in about 22 seconds |
| Torrent, 680 MB from one PC over USB | Whole, with a pause; all files identical |
| Both kinds of Remove, Clear, and Undo | Only the download's own files go |

## Code map

Kotlin, in [`android/app/src/main/java/io/github/udlhs/anydl/`](android/app/src/main/java/io/github/udlhs/anydl/):

| File | What it does |
|---|---|
| `App.kt` | Start-up, and whether the phone is on Wi-Fi |
| `MainActivity.kt` | The main window, and the sheet that opens after Share |
| `Screens.kt`, `Sheets.kt`, `SettingsScreen.kt` | The list, the sheets that slide up, and the settings |
| `Look.kt`, `Parts.kt` | Colours, text styles and shared pieces of the screens |
| `Engine.kt` | Sends messages to the Rust code, and asks Python about videos |
| `Model.kt`, `Downloads.kt` | What a download is, and the list on screen |
| `DownloadService.kt` | Keeps downloads running in the background |
| `Muxer.kt` | Joins picture and sound into one MP4 |
| `Played.kt` | Notes the videos that a web page loads |
| `BrowserActivity.kt`, `Sites.kt` | anydl's own browser, and the sign-ins |
| `PlayerActivity.kt`, `PlayerService.kt` | The player |
| `Files.kt`, `Pictures.kt` | Opening and sharing files, and small pictures |
| `Updates.kt` | Keeps yt-dlp new |
| `AppUpdate.kt` | Keeps anydl itself new |
| `Settings.kt`, `LicencesActivity.kt` | The saved choices, and the licences page |

Python, in [`android/app/src/main/python/`](android/app/src/main/python/): `lookup.py` finds the qualities of a video, and `updates.py` updates yt-dlp.

Rust, in [`core/src/`](core/src/): `jobs.rs` is the download list, `pieces.rs` downloads videos in small pieces, and `android.rs` is what Kotlin calls. Kotlin sends small JSON messages such as `{"do":"pause","id":3}` and gets `{"ok":…}` or `{"error":"…"}` back. To add one, extend the `match` in `jobs.rs` and call it with `Engine.ask`.

## Build

The app ID is `io.github.udlhs.anydl` and can't be changed any more. Debug builds add `.test`, so they sit beside the real app as "anydl test".

You need Android Studio with SDK 36 and NDK 28.2.13676358, Python 3.13, and Rust with the Android target:

```powershell
rustup target add aarch64-linux-android
```

Then open `mobile/android` in Android Studio and press Run, or:

```powershell
cd mobile/android
./gradlew.bat :app:assembleDebug
```

Outside Android Studio, Gradle needs `JAVA_HOME` and `ANDROID_HOME`. The APK is in `mobile/android/app/build/outputs/apk/debug`. It runs only on a 64-bit ARM phone, so the usual emulator on a PC can't run it. Gradle builds the Rust part by itself.

You don't need the signing key for this. Debug builds are signed with your own test key.

## Tests

The download list has its own tests, which run on the PC:

```powershell
cd mobile/core
cargo test
```

So do the choice of formats and the yt-dlp update, with a pretend PyPI. They need Python 3.13 with yt-dlp and curl_cffi:

```powershell
pip install yt-dlp curl_cffi==0.16.1
python -m unittest discover mobile/android/tests
```

## Making a release

1. Raise `versionCode` and `versionName` in [`build.gradle.kts`](android/app/build.gradle.kts).
2. If libraries changed, write the licence lists again: see [`about.toml`](android/about.toml) and [`licenses.py`](android/licenses.py).
3. Build with the signing key. It is not in the repository, and without it Android refuses the update:

   ```powershell
   cd mobile/android
   ./gradlew.bat :app:assembleRelease "-Panydl.signing=PATH\signing.properties"
   ```

4. Install it over the last release on a phone and try a download.
5. Tag it `mobile-v…` and publish the APK with its SHA-256. Installed copies find it within a day. Use `gh release create --latest=false`: the desktop download link points to the latest release.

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
2. A JavaScript runtime (QuickJS) for YouTube. 1080p was found without one, but yt-dlp warns that this is going away.
3. Sign in to a real site, such as a university or Facebook, and download something private.
