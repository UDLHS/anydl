# anydl on mobile: research and plan

Researched 2026-12-25, against anydl 0.1.8. The build has started in [`mobile/`](../../mobile/), and its README holds the current decisions.

Claims are marked where it matters: **[tested]** was run on this PC, **[inferred]** is a conclusion from the sources, and **[untested]** needs a prototype. Everything else comes from the linked source.

## 1. The answer

1. **Build for Android first.** Everything anydl does on Windows has a workable route there. On iPhone, Apple's rules block the video part and the system blocks the torrent and multi-connection parts in the background.
2. **Reuse the Rust engine and write a new native app around it** in Kotlin and Jetpack Compose. Don't port the desktop window.
3. **The share button replaces the browser extension.** Chrome on Android has no extensions. A small built-in browser covers sites that need a login or hide their video.
4. **Ship APKs on GitHub, not Google Play.** Play forbids the YouTube part and restricts the storage permission.
5. **Register as a verified Android developer before Google's worldwide rollout in 2027.** Without it, people installing anydl face a 24-hour wait.
6. **Prove four risky things on a real phone before designing screens** (section 8).

The hard part is not the download speed. It is keeping downloads alive in the background, and keeping yt-dlp working on a phone.

## 2. What happens to each desktop feature

| Desktop feature | On Android | Difficulty |
|---|---|---|
| Multi-connection downloads, safe resume, mirrors, speed limit | Same Rust code, different TLS library | Low |
| Queue, categories, settings, saved list | `jobs.rs` is 1,097 lines with only 5 lines that mention Tauri, so most can move to a shared crate | Low to medium |
| Torrents and magnet links | Same library (librqbit). Maglev already ships it on Android | Medium |
| Site Grabber, page scanner, web page as `.html` | Same Rust code, new screens | Low |
| YouTube quality list in about a second | `youtube.rs` is plain Rust and moves as it is | Low |
| Videos through yt-dlp | Python and a JavaScript runtime must ship inside the app | **High** |
| Joining video and sound (FFmpeg) | Android's own Media3 muxer for MP4; FFmpeg only if a format needs it | Medium |
| MP3 | Android has no MP3 encoder, so it needs LAME. M4A needs no conversion | Medium |
| Image galleries (gallery-dl) | gallery-dl is GPL-2.0-only, so it can't go inside an MIT app. Write a small photo lookup for TikTok and Instagram | Medium |
| Browser extension takes over downloads | Replaced by Share, "Open with" and the built-in browser | Medium |
| Browser logins used automatically | Only for sites signed in to inside anydl's own browser | **Weaker than desktop** |
| Clipboard watcher | Android 10+ [blocks reading the clipboard in the background](https://developer.android.com/about/versions/10/privacy/changes). Offer the link when anydl opens | Weaker |
| Tray icon, start with Windows | Notification with Pause and Resume, plus a restart after reboot | Medium |
| yt-dlp updates itself daily | Possible, because yt-dlp is Python code and not a native program | Medium |
| Install tools on first use (`toolkit.rs`) | **Not possible the same way.** See 4.3 | Redesign |

## 3. iPhone: why not now

| anydl feature | What Apple says |
|---|---|
| Saving videos | [Guideline 5.2.3](https://developer.apple.com/app-store/review/guidelines/): apps should not "include the ability to save, convert, or download media from third-party sources", and it names YouTube |
| Updating yt-dlp in the app | Guideline 2.5.2 bars downloading code that changes what an app does |
| Downloads in the background | [Background transfers](https://developer.apple.com/documentation/foundation/downloading-files-in-the-background) are run by iOS in a separate process and support only HTTP and HTTPS. The Rust engine and torrents can't run there |
| Longer background work | iOS 26 has [continued tasks](https://developer.apple.com/documentation/backgroundtasks/performing-long-running-tasks-on-ios-and-ipados). They start from a tap, and iOS may end them early or when the app is closed |
| Outside the App Store | The EU has alternative stores, but Apple [revoked the torrent app iTorrent there in 2025](https://torrentfreak.com/?p=271377) |

It would also need a Mac to build and a paid developer account. In Sri Lanka, Statcounter put Android at [about 86% of phones in November 2026](https://gs.statcounter.com/os-market-share/mobile/sri-lanka) (mid-2026 readings were nearer 80%).

**Later option for iPhone:** "Send to my PC". The phone shares a link and anydl on Windows downloads it. That avoids every rule above. It needs new work, because anydl's bridge only listens to the same PC today.

## 4. Android rules that shape the design

### 4.1 Background downloads

Android stops ordinary apps soon after they leave the screen. Three mechanisms matter:

| Mechanism | Limit | Fit |
|---|---|---|
| Foreground service, type `dataSync` | [6 hours in 24](https://developer.android.com/develop/background-work/services/fgs/timeout) in the background, shared by all of the app's services of that type. Resets when the user opens the app | Poor for big torrents |
| [User-initiated transfer job](https://developer.android.com/develop/background-work/background-tasks/uidt) (Android 14+) | No number in the docs. Android's source has defaults of a [6-hour guarantee, a 12-hour limit per run and 24 hours in total](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/apex/jobscheduler/service/java/com/android/server/job/JobSchedulerService.java), which phone makers can change | Google's recommendation; needed for a Play version |
| Foreground service, type [`specialUse`](https://developer.android.com/develop/background-work/services/fgs/service-types) | No time limit documented. Google reviews it, but only on Play | **Best for an APK outside Play** |

**Choice:** one `specialUse` service for files, videos and torrents. AB Download Manager, Seal, YTDLnis and Maglev all declare it in their manifests.

Android can still kill the app for memory or heat, and some phone brands are stricter than Google. So safe resume, already anydl's strength, is what makes this dependable. The app must save progress often and pick up by itself.

### 4.2 Where files go

- On Android 11+, an app can write its own files to `Download/` [using normal file paths, without a storage permission](https://developer.android.com/training/data-storage/shared/media). The engine works with file paths, so this suits it.
- Google says random writes through those paths can be [up to twice as slow](https://developer.android.com/training/data-storage/shared/media). anydl writes many parts at once, so this must be measured. It already buffers 1 MB per connection, which should help. **[untested]**
- An SD card or a folder the user picks goes through a different API without ordinary paths. Maglev downloads first and copies afterwards, and a user reports [large SD card downloads getting stuck](https://github.com/Kaos599/Maglev/issues/913). Leave it out of the first version.
- Avoid the "All files access" permission. A download manager isn't on [Play's list of allowed uses](https://support.google.com/googleplay/android-developer/answer/10467955), and it's a worrying thing to ask people for.

### 4.3 No downloading programs

Since Android 10, an app [can't run a program from its own writable folder](https://developer.android.com/about/versions/10/behavior-changes-10). Desktop anydl does exactly that with yt-dlp, Deno and FFmpeg.

- Native parts (Python, the JavaScript runtime, any FFmpeg) must be inside the APK.
- yt-dlp itself is Python code read by an interpreter, so it can still be updated separately. Seal, YTDLnis and Maglev do this.

### 4.4 Newer Android versions

- **16 KB memory pages:** native libraries must be built for them. The popular yt-dlp package still has [FFmpeg parts that crash on such devices](https://github.com/yausername/youtubedl-android/issues/365).
- **Android 17:** an app targeting it needs [permission to reach the local network](https://developer.android.com/about/versions/17/behavior-changes-17). That affects "send to PC", UPnP and local torrent peers.

## 5. Videos: the highest risk

yt-dlp now needs [a JavaScript runtime for full YouTube support](https://github.com/yt-dlp/yt-dlp/wiki/EJS), and yt-dlp 2026.12.12 needs Python 3.11 or newer. YouTube is also rolling out [proof-of-origin tokens](https://github.com/yt-dlp/yt-dlp/wiki/PO-Token-Guide), so breakages will keep coming on every platform.

| Way to run yt-dlp | For | Against |
|---|---|---|
| **[Chaquopy](https://chaquo.com/chaquopy/doc/current/versions.html)** (Python inside the app) + QuickJS | MIT, active, Python 3.10–3.15. Someone already publishes [yt-dlp packaged this way](https://central.sonatype.com/artifact/dev.ffmpegkit-maintained/yt-dlp-android) | Less proven with QuickJS. **[untested]** |
| **[youtubedl-android](https://github.com/yausername/youtubedl-android)** | Used by Seal and Maglev; includes QuickJS | **GPL-3.0**. Last release November 2025, still marked pre-release. Open reports of [slow QuickJS starts](https://github.com/yausername/youtubedl-android/issues/371) and a [failed yt-dlp update](https://github.com/Kaos599/Maglev/issues/740) |
| Own Python and FFmpeg builds | Full control. YTDLnis does this | Much more upkeep |
| NewPipe Extractor | Fast, no Python | GPL-3.0, few sites, a second code path to maintain |
| Our own server | Small app | Costs money, sees users' links, breaks anydl's privacy promise |

**Choice:** try Chaquopy with QuickJS first, and keep youtubedl-android as the fallback. The licence is a real decision: anydl is MIT, and an APK containing youtubedl-android would have to be released under GPL-3.0. The engine could stay MIT. **[inferred]**

**TikTok and Instagram:** yt-dlp asks for `curl_cffi` here, which makes it look like a real browser. youtubedl-android apps such as Seal lack it and [fail on Instagram](https://github.com/JunkFood02/Seal/issues/2566). `curl_cffi` publishes [Android builds](https://pypi.org/project/curl-cffi/#files) for 64-bit ARM and Python 3.13 to 3.15, which is another reason to choose Chaquopy. Use 0.16.1: newer ones need `cffi` 2.1.1, and Chaquopy's newest for Python 3.13 is 1.17.1.

**[tested on Windows only]** With those exact versions, a Dailymotion link that fails without `curl_cffi` works. TikTok, Instagram, Facebook and X couldn't be tested, because the network used blocks them.

Two things already in anydl help:

- It downloads the streams itself and uses yt-dlp only to find them, so yt-dlp never needs to run FFmpeg.
- The quality list for a single YouTube video comes from Rust in about a second, which hides Python's slow start.

Run Python in its own process, so a stuck lookup can be stopped without killing downloads.

## 6. Getting links into the app

| Way in | Notes |
|---|---|
| **Share → anydl** | The main route. Works from Chrome, YouTube, Instagram, TikTok and most apps. Show a small sheet over the current app: name, size, quality, Download |
| **Open with** | For magnet links, `.torrent` files and typed downloads |
| **Built-in browser** | For logins and pages that hide their video. It can see media requests as the extension does now (`background.js` already has the matching rules) |
| **Offer the copied link** | When anydl is opened |
| **Firefox and Edge extensions** | Both support extensions on Android. Later, if people ask |

What to know:

- **Chrome:** a Google engineer confirmed in [October 2026](https://groups.google.com/a/chromium.org/g/chromium-extensions/c/tCUm3kceybk) that there are no plans for extensions on Android.
- **Plain web links:** from Android 12, they open only in browsers or in the site's own app. Maglev's [design notes](https://github.com/Kaos599/Maglev/blob/HEAD/handbook/designs/open-with-browser.md) cover this. It is why Share matters more than "Open with".
- **Google logins:** Google [blocks sign-in inside embedded browsers](https://developers.googleblog.com/en/upcoming-security-changes-to-googles-oauth-20-authorization-endpoint-in-embedded-webviews/). Sites with their own login form should work in the built-in browser, but "Sign in with Google" won't. A university Moodle that uses Google sign-in would be affected, so test eKel early.

That last point matters most for the "never more friction than IDM" rule. A phone app can't read Chrome's logins, so the user signs in once more inside anydl. Every Android downloader has this limit.

## 7. Competitors and distribution

### 7.1 Who is already there

| App | Files | Torrents | Video sites | Open source | Notes |
|---|---|---|---|---|---|
| **[Maglev](https://github.com/Kaos599/Maglev)** | Yes | Yes | Yes | GPL-3.0 | Closest rival. Rust and librqbit, like anydl. Started November 2026, 1,700 stars, 45 MB |
| [Gopeed](https://github.com/GopeedLab/gopeed) | Yes | Yes | Through add-ons | GPL-3.0 | 30,000 stars, also on desktop |
| [AB Download Manager](https://github.com/amir1376/ab-download-manager) | Yes | Not listed | Not listed | Apache-2.0 | 20,000 stars, desktop and Android, 14 MB |
| [YTDLnis](https://github.com/deniscerri/ytdlnis) | No | No | Yes | GPL-3.0 | Very active, 68 MB |
| [Seal](https://github.com/JunkFood02/Seal) | No | No | Yes | GPL-3.0 | 32,000 stars, last stable release October 2024 |
| 1DM | Yes | Yes | Not YouTube | No | Ads, paid version without them |

Maglev proves the plan works and also means "all in one" is no longer unique. anydl's openings are:

- **Correct files.** Resume that proves it's the same file, and checksum support.
- **Phone and PC together.** Same engine and look on both, and sending downloads between them.
- **Simplicity.** Maglev already has torrent search, debrid, an assistant and statistics. anydl can be the calm one.
- **University files.** Moodle, the Site Grabber and "all PDFs of this course" are things I found no rival advertising.
- **Sinhala and Tamil.** Same.

Read these projects for lessons, but don't copy code from the GPL ones into MIT anydl.

### 7.2 Where to publish

| Place | Verdict |
|---|---|
| **GitHub releases** | Start here, with [Obtainium](https://github.com/ImranR98/Obtainium) for updates. One APK per processor type keeps it small |
| **IzzyOnDroid, F-Droid** | Next. YTDLnis is on both. F-Droid [builds from source](https://f-droid.org/docs/Inclusion_Policy/) and wants consent before extra executables are downloaded |
| **Google Play** | Not with YouTube. Play bars apps that [use a service against its terms](https://support.google.com/googleplay/android-developer/answer/9888379) or [save streams without permission](https://support.google.com/googleplay/android-developer/answer/9888072). A cut-down edition without video sites could be tried later |

### 7.3 Google's developer verification

- Since 30 September 2026 it applies to [participating stores in Brazil, Indonesia, Singapore and Thailand](https://developer.android.com/developer-verification). It goes worldwide in 2027, with no month given. Sri Lanka isn't named separately.
- After that, an unregistered app needs the ["advanced flow"](https://developer.android.com/developer-verification/guides/faq): developer mode, a restart, a one-day wait, then a confirmation.
- The full account costs $25 and needs an identity check. The [free student and hobbyist account](https://developer.android.com/developer-verification/guides/limited-distribution) is capped at 50 devices, so it suits testing but not a public release.
- Google says it checks who the developer is, not what the app does.

The package name and signing key are permanent, so choose them once and back up the key. The memory notes for this project also mention another Android app called "AnyDL". One search didn't find it. Check properly before choosing the name.

## 8. Recommended build

```
Kotlin + Compose    screens, share sheet, notification, service, built-in browser
        |           UniFFI (generated bindings)
Rust: shared core   queue, settings, saved list (moved out of app/src-tauri)
Rust: engine        downloads, resume, torrents, Site Grabber, YouTube peek
        |
Python process      yt-dlp + QuickJS, only for finding video links
```

**Why not Tauri for Android?** It would run, but the desktop screen is a wide table made for a mouse and needs a redesign anyway. The hard parts (service, share sheet, browser, storage) are Kotlin in either case. Tauri would add a layer without saving much. **[inferred]**

**Minimum version:** Android 11. File paths work without extra permissions from there, and Statcounter's figures for [Sri Lanka](https://gs.statcounter.com/android-version-market-share/mobile/sri-lanka) put Android 11 to 16 at about 82% of Android phones.

### Engine changes needed

**[tested]** A throwaway copy of the 0.1.8 engine was built for 64-bit ARM Android with NDK 28. File downloads, torrents and the YouTube quality list all linked into one 13 MB library, already aligned for 16 KB pages. The engine source files needed no changes, only the TLS choice and the clipboard crate in `Cargo.toml`. It has not been run on a phone.

- Use `rustls` instead of `native-tls`, which needs OpenSSL on Android. Check that servers behave the same. **Done.**
- Work around a [librqbit crash on HTTPS trackers](https://github.com/ikatson/rqbit/pull/722) on Android. The fix is proposed but wasn't in 9.1.0. **Done:** the app starts Android's certificate checker first.
- Finish downloads without hard links, which Android's shared storage doesn't have. **Done.**
- Take folders from the app instead of `LOCALAPPDATA` and `USERPROFILE` (`hosts.rs`, `toolkit.rs`, `jobs.rs`).
- Put a small interface in front of `media::Tools`, so the phone can supply yt-dlp and the muxer its own way.
- Keep the clipboard crate out of the Android build. Only the command-line program and the desktop app use it.

### Step 0: four tests on a real phone

Do these before any design work. Each can change the plan.

| Test | Passes when |
|---|---|
| **Engine:** 1 GB file to `Download/`, 1 against 8 connections | Hash is right, and disk writing isn't what limits speed |
| **Background:** screen off for several hours, on the user's own phone and one strict brand such as Xiaomi | It finishes, or resumes by itself |
| **yt-dlp:** Chaquopy + QuickJS on five sites, then update yt-dlp in place | Links in a bearable time, and the update survives a restart |
| **Logins:** sign in to a course site in the built-in browser and download a lecture file | The file arrives, not a login page |

### Then

1. **First version:** share sheet, files with resume, queue, notification, YouTube and other video sites, MP4 and M4A.
2. **Second:** built-in browser with logins and video detection, torrents, MP3.
3. **Third:** Site Grabber, galleries, SD card, sending links between phone and PC, Sinhala and Tamil.

## 9. What this research didn't settle

- No phone or emulator was available, so nothing has run on Android.
- yt-dlp speed and success rate on a phone are unknown.
- How aggressively each phone brand stops background apps wasn't researched in depth.
- The Play and F-Droid conclusions are readings of their policies, not answers from them.
- Competitor details come from their own pages and manifests. The apps weren't installed.
- Copyright law and YouTube's terms in Sri Lanka weren't researched.
