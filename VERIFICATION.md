# anydl reliability review

## What was verified

| Area | Check | Result |
|---|---|---|
| Engine library and CLI | 27 Rust unit tests: parsing, validators, cookie scoping, resource identity, torrent names, yt-dlp update rollback | Passed |
| HTTP transfers | 26 integration tests on local servers: credentials (7), resume identity (11), integrity (8) | Passed |
| Desktop | 14 Rust tests: scoped cookies, ownership of partials and torrent files, damaged-file recovery, inbox, encrypted storage, version consistency | Passed |
| Browser handover | 8 Node tests using mocked Chrome events and Web Crypto | Passed |
| Abrupt shutdown | A release CLI child process killed at 10 %, 40 % and 75 %, then resumed | Passed; 0.8–1.3 s of transfer lost |
| Local benchmark | 240 runs of 0.1.1, 0.1.2 and curl, 100 KB to 100 MB, four server behaviours | All matched the source SHA-256 |

Numbers for 0.1.2 (2026-12-18). See [REVIEW-0.1.2.md](docs/development/review-0.1.2.md) for every finding, its cause, the fix and the test that proves it.

### File integrity

The regression test starts with a partial file from one URL and requests another file of the same name and size with no validators. The old bytes stay untouched. The new output matches the expected data byte for byte. A separate test confirms that an identical ETag from an unrelated URL does not authorize reuse.

The integration suite also covers a valid checkpoint, a position beyond the end of a segment, overlapping download names, cancellation and restart, changed ETags, incorrect range totals, missing range headers, HTTP 200 in response to a conditional range request, and HTTP 416. The last five cases must leave the final destination unpublished.

The abrupt shutdown test used 12 MiB of random data. The resumed file matched its SHA-256 and the server received requests for exactly the uncheckpointed portion, excluding the one-byte probe.

### Browser handover

Update the app and the extension together. Pair through **Help → Browser extension**. Browser logins are used by default since 0.1.2 and can be turned off in the popup. Keep the pairing code private. An authenticated receipt means the desktop inbox saved a request. The user still decides whether to start the download.

Chrome can finish while the app is accepting a request, and a lost receipt can leave both a browser copy and a desktop prompt. Check browser history before retrying. An interrupted session can leave temporary plaintext cookie files until the next app launch. Paused jobs can retain encrypted login data and private download links may appear in history and resume metadata.

### Performance

For this small localhost fixture, median elapsed time was 0.123 s for curl, 0.676 s for fixed 16, and 0.681 s for adaptive mode. These two rounds verify the script and expose short-transfer overhead. They cannot establish internet throughput or rank anydl against IDM. The engine checks progress on a 500 ms timer. Measure completion latency separately before changing the adaptive algorithm.

### Second review (2026-12-18)

A second review of the changes above found four problems. Each is now fixed.

- **Signed links.** Resume no longer requires the same final URL. GitHub and S3 links change once they expire, while the file behind them stays the same. A sidecar now matches on the original link plus a strong validator, and `If-Range` still guards every request. New test: `refreshed_signed_url_resumes`. It failed before the fix and passes after it. Test data is now position-dependent, so bytes written at the wrong offset are detected.
- **Same-site redirects.** Credentials now follow a redirect when it stays on the same host and port. An HTTP-to-HTTPS upgrade also keeps them. Credentials are dropped once the link leaves the site. (0.1.2 replaced this with per-request cookie scoping and per-destination headers; see below.)
- **Deleted downloads.** Deleting an unfinished file job removes its `.anydl-part` and `.anydl`, but only when the sidecar records the job's own link. New test: `removes_only_its_own_partials`.
- **Damaged settings or download list.** A damaged `downloads.json` or `settings.json` is renamed to `*.broken-<time>.json`, and the app starts with a fresh file and tells the user. Before this fix, the app would not open.

Checked on the installed build:

- Requests without pairing get 403, including old plain-JSON requests and a web page origin.
- A paired add gets a valid receipt and appears once, even when the same message is sent again.
- A message stamped one hour old is refused.
- The damaged-list recovery works.

Checked on real servers:

- Google, GitHub, VideoLAN, Node.js, Python, GNU, Blender, Microsoft and kernel.org all return a validator, so these downloads keep using multiple connections.
- A GitHub download killed midway resumed at 4.5%, and its SHA-256 matched the published checksum.

In 0.1.1 a hard kill could lose up to 1 MiB per connection plus about 4 s of data. 0.1.2 writes and checkpoints every second.

### Third review (0.1.2)

An engineering review confirmed two P0 problems in 0.1.1: a refreshed signed link kept sending the old Cookie and Authorization headers to wherever it now pointed (including another host or port), and resume could join bytes from a different resource behind the same link. It also confirmed unscoped cookies, unsafe deletion of partials and torrent folders, loss of a damaged download list, a blocking inbox message, torrent names that could leave the download folder, slow checkpoints and a 500 ms completion delay. All are fixed with tests that fail on 0.1.1. Details: [REVIEW-0.1.2.md](docs/development/review-0.1.2.md).

### Media tools, first start and logins (2026-12-20)

- Chrome 159 in a temporary profile with "Ask where to save each file" on: with the previous extension, Save As opened for a link and for the PDF viewer's download button although anydl had taken the file. With the new one it doesn't, and with anydl closed it still does.
- 59 engine tests, 16 app tests and 11 Node tests pass. One app test plays a registration-only site: the server refuses with 403 unless the browser's session cookie and User-Agent arrive, and the file then downloads. New ones cover a download whose checksum doesn't match, zip entries that point outside the folder, finding each tool on its own, not updating the user's own yt-dlp, and turning browser logins off.
- `anydl --install-tools` fetched all four tools from their official pages into an empty folder, with matching checksums.
- A separate copy of the app (own id and data folder) was driven through its real window: first-start questions, the tools prompt, stopping and continuing the install, and then an MP3 of the openly licensed film Big Buck Bunny from archive.org.
- The Moodle 407 answer was reproduced on a real server without a login, and the new message is shown.
- Not checked: YouTube with the new FFmpeg build (YouTube answered 429 to the test network, with the old tools too), updating an installed 0.1.1, a signed-in Moodle download through the extension, and torrents with UPnP switched on or off.

### Browser downloads (0.1.3 and 0.1.4)

0.1.3 was checked with the installed app, the paired extension and Google Chrome together: a signed-in PDF, a refused request that Chrome then finished itself, a form download, a file of unknown size with Pause and Resume, and a timed comparison with Chrome and IDM on a local server. Every file matched its SHA-256. The details, including what was not checked, are in [browser-0.1.3.md](bench/results/browser-0.1.3.md).

0.1.4 adds the Download File Info step for browser downloads and the YouTube quality list. It passes 60 engine tests, 17 app tests and 38 Node tests (handover, progress window, YouTube list and crash recovery).

### Retry after a 407 answer (0.1.6)

New tests use local servers that answer the first partial request with 407. They check that anydl retries once with the same cookies and browser name, that a real proxy login request is reported and not retried, and that a Moodle file is left to Chrome when the site sends a login page. 62 engine tests, 18 app tests and 38 Node tests pass. Not checked: a signed-in download from a real Moodle site.

### Mislabelled files, preview links and saving pages (0.1.7)

A local server plays Moodle: it labels a notebook as a web page, answers the first partial request with 407 and sends its login page without the session cookie. Tests check that the notebook downloads byte for byte with and without partial requests, and that the login page is never saved under the notebook's name. Other tests cover GitHub, GitLab, Hugging Face, Codeberg and Bitbucket preview links, finding the same file on a download page, and naming a saved page after its title. 68 engine tests, 19 app tests and 38 Node tests pass.

A separate copy of the app was driven through its real window: the notebook, a login page saved as `.html`, and a 16 MB PDF from a GitHub preview link, each matching its SHA-256. Not checked: a signed-in Moodle page through the extension, and pages that build their content with JavaScript (anydl saves the HTML the server sends, as IDM does).

### Faster YouTube lookup (0.1.8)

Unit tests cover which links count as a single video, reading a video page, and leaving login, live, consent and damaged pages to yt-dlp. 72 engine tests, 19 app tests and 38 Node tests pass. One more test reads real pages and only runs on request.

A separate copy of the app was driven through its real window with a 42-second video, on a slow connection: Download File Info was ready after 1.1 s and 0.8 s, against 20.5 s and 9.8 s with the previous version. Title, length and sizes matched yt-dlp's own answer, and the 1080p download finished with picture and sound. Four other public links were read directly: three videos in 1.1 to 2.1 s, and a link to a video that doesn't exist was left to yt-dlp. Not checked in the window: live, private and age-restricted videos, and Shorts.

### Videos in players from another site (0.1.9)

Tests cover keeping the media of each frame apart, also after Chrome puts the extension to sleep, choosing the video among the addresses a page played, and sending the player's address with each request. 73 engine tests, 21 app tests and 41 Node tests pass.

A separate copy of the app was driven through its real window with the real extension, in a temporary browser profile. The test page held a player from another host, and its video server refused requests without the player's address. The video was saved whole in every quality, and also when there was only one. With no video to find, anydl showed an error and didn't offer the page. The same was then checked by hand on a real site. Not covered: subtitles in a separate file, copy-protected video, and finding these videos from a pasted page link.

### Security fixes and YouTube Mixes (0.1.11, Android 0.1.3)

New tests cover what a site can control: file names and endings, page and torrent sizes, faked clicks in the extension, and what may run in anydl's window. 82 engine tests, 24 app tests, 25 tests of the phone's download list and 43 Node tests pass.

A separate copy of the PC app was driven through its real window, started in a folder with a planted `yt-dlp.conf`: its command didn't run. A page that described a program as a video got an `.mp4`, a file name with a hidden ending showed the real one, and every download was marked as coming from the internet. A normal video, a plain file, a file from python.org and a YouTube video downloaded, as did the videos on pages at `/bat` and `/zip`.

On a phone (TECNO POVA 5, Android 14), a separate copy of the app passed the same page, file name, video and YouTube checks. A `.torrent` file opened, and one of 66 MB was not opened.

On the same phone, a YouTube Mix opened with its 25 videos, and two picked videos were saved in 1080p. One of them had always stopped with "the link now redirects elsewhere"; with the fix it continued from 32% and finished. Not checked: changing networks during a real download (a test with a local server covers dead links).
The Mix link that had failed was opened in a separate copy of the PC app: 25 videos were listed after 3.3 s, and the first one downloaded. A video without a Mix is offered on its own. The welcome window was checked in a browser preview: ticked for a new user, nothing on before saving, and unchanged choices for someone who updates.

The release builds of 0.1.10 and Android 0.1.2, which were withdrawn because of the Mix links, had been installed over the previous versions. On the PC, the list of 43 downloads and the settings stayed. The extension reloaded itself after the first download in Chrome, and the next one opened in anydl. On the phone, the list stayed, and a video titled just `mp3` was saved as `mp3.mp4`. Not checked: a page that fakes clicks in a real browser (a test with a pretend browser covers it), and opening a `.torrent` file on the PC.

### Automatic updates (0.1.12, Android 0.1.4)

Checked with copies of a lower version that looked for updates on a local server.

On the PC, the copy ran in the tray, found the signed 0.1.12 45 seconds after it started, installed it and started again in the tray. All 43 downloads stayed, and the extension's folder had the new version. Not checked for real: the **Update to…** button, updating on exit, and a wrong signature.

On a phone (TECNO POVA 5, Android 14), the copy offered 0.1.4, opened Android's permission page, and installed the update after it was allowed. In a second test with the permission there, it downloaded the update when opened, and installed it a few seconds after leaving the app, with no tap. The list stayed both times. That copy didn't look at the kind of network, so waiting for Wi-Fi is not checked, and neither are Android 11 and other phones.

### Faster start of videos, and the Download complete window (0.1.13)

83 engine tests, 25 app tests and 43 Node tests pass. One of them checks that a video is looked up only once for the window and the download.

A separate copy of the app was driven through its real window. A YouTube video was opened as the extension does it, and **Start Download** was clicked 8 seconds later: the first bytes came after 1.3 s, and the 1.6 MB video was saved after 2.9 s. Before, yt-dlp's 7 to 12 seconds began only then. The Download complete window appeared, also with anydl in the tray, on top and without taking the focus. A second download was added to it, and turning it off and on again worked. Not checked: waiting for a full-screen program, and a video whose link was pasted.

### The banner for new versions (0.1.14, mobile 0.1.5)

The installed 0.1.12 on a PC was updated to 0.1.13 through the public GitHub release, after **Check now** in Options.

- **PC:** a test copy that took itself for 0.1.12 found the public 0.1.13 and showed the banner. **Update now** during a download waited for it, and **Later** hid the banner. Not checked: installing from the banner. It calls the same function as before.
- **Phone (Android 14, a test copy with a pretend release):** the card came back after anydl was ended. **Update now** opened Android's permission page once, then downloaded and installed the version. During a download it waited for the end. The notification opened anydl again. Google Play Protect wanted to scan the version it had never seen, which took two taps. It didn't ask for the same file again.

## Remaining validation

- Repeat the browser checks after a browser restart, with several requests at once and with login-required video.
- Test live torrent and media workflows. (yt-dlp update rollback is now tested with a stand-in yt-dlp in a temporary folder.)
- Test HTTPS end to end: the HTTPS downgrade rules are covered by unit tests only.
- Exercise disk-full, disconnected external drive, file locks, sleep and wake, and power loss on a test machine. The process interruption test does not simulate a power cut.
- Measure sustained CPU, memory, disk and network use over long real downloads, and repeat controlled comparisons with IDM, aria2 and browsers. No adaptive tuning decision was made from localhost timings.

See [test commands](engine/README.md#reliability-checks) and [how the app works](app/README.md).
