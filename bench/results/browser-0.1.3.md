# anydl 0.1.3 browser verification

20 December 2026 · Windows · Google Chrome 159.0.8154.112 · IDM 6.43 build 18

## Diagnosis and installed check

The original installed 0.1.2 executable was built at 10:58:48 and started at 11:01:45. Its packaged script already had `onDeterminingFilename`. Chrome's Details page showed an unpacked copy under `app/src-tauri/target/release/extension` that still called `onCreated`. Both showed the same version. The old script sent no size and could lose the filename as well.

The local NSIS update installed 0.1.3. The previously paired unpacked folder was refreshed in place and reloaded in Chrome. The extension ID stayed the same. Chrome displayed “Connected · 0.1.3”. The installed app listened only on 127.0.0.1 port 47321. Existing browser requests remain accessible via Browser requests.

The final installer SHA-256 is `2DF57A536BA79939BDA26F6608586F5C955F4FB365BDADE741A173CA9994FA68`.
The installed and active-folder background scripts both hashed to `621CCE5A60A7188456B94C29CB93E74157317D1FC63A29B0D62A57761D3D7004`.

Future installer updates write the installed extension folder. The unpacked D: build folder is a separate copy. A future version mismatch needs the two copies brought back into sync. For permanent installer-managed files, load the installed extension folder and pair again if Chrome assigns a new ID.

## Real browser and installed app

| Case | Observed result |
|---|---|
| University Moodle PDF viewer | Download opened anydl without a Chrome Save As window or login prompt. Repeated on the final installed build. The 197,926-byte result matched the earlier saved file. |
| Moodle response | `Range: bytes=0-0` yielded HTTP 206, `Content-Length: 1`, `Content-Range: bytes 0-0/197926`, ETag and Last-Modified present. The one-byte length describes the probe. The total comes from Content-Range. |
| CIC MalDroid CSV archive | Both the direct file URL and the normal CSV listing returned “Registration required” in Chrome. There was no file response to measure. The cause of the prior CIC slowdown remains unverified. |
| Local authenticated PDF | The test server required a Chrome User-Agent and a matching HttpOnly cookie. Chrome's PDF viewer button handed the file to anydl. Its SHA-256 matched the fixture. |
| Local early denial | Chrome's original GET received HTTP 200. The app request received HTTP 403. Chrome saved all 4,194,304 bytes with the expected hash. The anydl history records the refused attempt. |
| Local POST | The server received one POST and no GET for that file. Chrome saved the expected 4,194,304 bytes. |
| Local unknown length | The app's range request received HTTP 200 with Content-Length, Content-Range, ETag and Last-Modified all absent. The title showed received bytes. The real Pause and Resume buttons held and continued the same response. Final length and hash matched. |
| Cancel | The control was visible on the installed app. Automated tests exercise its UI command and cancellation of a held real HTTP response, including the absence of a final file or partial after cancellation. The live window was resumed to verify its output. |

The browser keeps its original request during startup. After anydl receives bytes, an explicit later failure can trigger a new Chrome GET while the extension worker is monitoring. A fresh GET may fail for one-use links. A browser or app crash can interrupt monitoring. Restart-safe resume requires a valid range and a strong validator. A held non-range response can expire if the server disconnects.

## Matched transfers on loopback

Run `node bench/browser.cjs 47820` and open the printed URL. The same deterministic 16 MiB payload is served in 64 KiB chunks with a timer per connection. The server deliberately permits more aggregate throughput with parallel connections. Chrome used a Guest window for the browser baseline. IDM used its installed executable. anydl used a click in normal paired Chrome and the installed desktop app.

| Server response | Chrome | IDM | anydl including browser handoff |
|---|---:|---:|---:|
| Valid ranges and ETag | 4.018 s | 1.121 s | 0.588 s |
| HTTP 200, no length or ranges | 4.057 s | 4.041 s | 4.151 s |

One run per client and mode. Times use the server log from the first request to the final payload send or last required IDM split disconnect. They include the original browser request for anydl and exclude file-dialog time, final disk sync and assembly. On the single stream anydl's own request lasted 4.044 seconds after the initial handoff. All six files matched SHA-256 `E3ABE50CB59570EA09C72A74BB226C68DACFECEA9C13ACF48E7A394F7D41DEAD`. These results do not establish an internet speed ranking.

| Client | Range start → end (ms) | Single start → end (ms) |
|---|---|---|
| Chrome | 1797747465777 → 1797747469795 | 1797748122363 → 1797748126420 |
| IDM | 1797746528496 → 1797746529617 | 1797748140247 → 1797748144288 |
| anydl | 1797748840404 → 1797748840992 | 1797748827209 → 1797748831360 |

## Automated checks

- 60 engine tests passed, including range validation, stale partials, scoped credentials, stream reuse and cancellation while held.
- 17 desktop tests passed.
- 19 Node tests passed across `tests/handoff.cjs`, `tests/progress.cjs` and `tests/recovery.cjs`. Recovery killed a release CLI at 10%, 40% and 75% and verified the resumed bytes.
- The release CLI and app were built on C:. Packaging used `npx --yes @tauri-apps/cli@2 build --bundles nsis` from `app/`.
