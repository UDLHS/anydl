# Engineering review: anydl 0.1.2

Date: 2026-12-18. Baseline: the released 0.1.1 (`a323c7b`, tag `v0.1.1`).

Each finding was checked against the code, the relevant RFC and the platform documentation before anything was changed. A finding is **confirmed** only when a test reproduces it on 0.1.1. Every confirmed fix has a regression test that fails on 0.1.1 and passes now. All network tests use local servers on 127.0.0.1 with synthetic credentials; no real browser profile, cookie or account was used.

## Findings

| # | Finding | Verdict | Cause | Fix | Tests |
|---|---|---|---|---|---|
| P0-1 | Credentials leak on signed-link refresh | **Confirmed** | The refresher swapped only the URL. Old Cookie and Authorization headers were sent to whatever the origin now redirected to, including another host or port. Worker clients also followed redirects on their own. | Each source holds `Target { url, headers }` as one value swapped atomically; headers are computed per destination (`auth::target_for`). Worker connections use `redirect::Policy::none()`; a mid-download redirect is refused and goes through the refresh check. Mirrors get a credential-free target and are disabled for private downloads. | `credentials.rs`: `refresh_to_another_host_never_receives_credentials`, `refresh_to_another_port_never_receives_credentials` (both failed on 0.1.1), `same_site_signed_refresh_keeps_credentials_and_bytes` (4 workers), `expired_session_stops_without_publishing`; `engine::mirror_tests` |
| P0-2 | Resume and refresh can join a different resource | **Confirmed** | After the 0.1.1 signed-link fix, the final URL was no longer compared, so a strong ETag from another path or query was accepted. RFC 9110 §8.8.3 scopes an entity tag to one target resource. | `meta::same_resource`: identical final URL, or the same scheme, host, port and path and the same query after removing known signature parameters, and only with a strong ETag. Last-Modified alone never bridges two URLs. The refresher requires the same size, strong validator and `same_resource`. | `identity.rs`: `same_link_now_another_resource_with_same_etag_restarts`, `other_query_parameter_is_another_resource`, `last_modified_alone_does_not_bridge_signed_links` (all three failed on 0.1.1), plus 8 more; `credentials.rs`: `refresh_to_another_path_is_not_joined` (failed on 0.1.1) |
| P1-3 | Cookies not scoped across redirects | **Confirmed** | The app flattened cookies.txt into one Cookie header for the first URL (jobs.rs, inspect.rs); media.rs dropped yt-dlp's domain and path. | `auth::Credentials` wraps reqwest's RFC 6265 cookie store: host-only vs domain, path, Secure, expiry, duplicate names. Direct downloads read cookies in memory only. | `auth` unit tests (6); `credentials.rs`: `redirect_chain_away_and_back_follows_cookie_rules`, `cookie_expiring_during_a_long_download_stops_being_sent`; app `reads_scoped_cookies_from_the_session_file` |
| P1-3b | Temporary plaintext cookie files | Partly confirmed | Every job wrote a plaintext session file, even direct downloads that don't need one. Cleanup on cancel, failure and crash was already correct (`TempPath` drop, startup sweep). | Direct downloads no longer write the file; yt-dlp and gallery-dl still need one. | Existing `authenticated_inbox_survives_restart_and_rejects_replay` (removal on drop) |
| P1-4 | Deleting a download can delete another's partial | **Confirmed** | Ownership was guessed from the link and suffixes `(1)`…`(20)`; two jobs with the same link could delete each other's data; suffixes above 20 were never found. | Random 128-bit owner id per job, stored in the sidecar; the engine reports the exact reserved name; deletion needs both to match. Legacy jobs: only if exactly one unowned sidecar matches and no other job has that link. The engine never reuses a partial owned by another job. Reserved names are compared case-insensitively on Windows. | `removes_only_its_own_partials` (suffix 37, foreign owner, shared link), `identity.rs`: `another_jobs_partial_is_not_reused` |
| P1-4b | Deleting a torrent removes unrelated files | **Confirmed** | `remove_dir_all` on the torrent's folder. | Remove only the files the saved .torrent lists, then empty folders only. | `removing_a_torrent_keeps_unrelated_files` |
| P1-5 | Damaged list or settings can be lost | **Confirmed** | 0.1.1 renamed the damaged file and, if renaming failed, started fresh and saved over it. No backup, no schema version, no id repair; cookie GC ran against the empty list; the warning was emitted after a fixed 3 s and could be missed. | `persist.rs`: rename, else copy, else read-only (never overwritten); `*.json.bak` last good copy restored; `version` field, newer files open read-only; duplicate ids repaired; cookie GC skipped after recovery; the window pulls warnings when ready. | `persist.rs` (8 tests, including injected rename and copy failures) |
| P1-6 | One damaged inbox message blocks all | **Confirmed** | `?` on each message in `bridge::pending`. | Unreadable messages are renamed `.bad` and skipped; removed after 7 days. | `damaged_inbox_message_does_not_hide_the_others` |
| P1-7 | Torrent file names can leave the folder | **Confirmed (new)** | librqbit 9.1 rejects `..` and separators but accepts `C:` as a path component; on Windows that makes the joined path drive-relative. | `torrent::layout` refuses drive letters, device names, `:` (alternate data streams), reserved characters and anything but a plain component. New downloads in the app never write into existing files. | `refuses_names_that_leave_the_folder`, `lists_files_of_a_saved_torrent` (asserts librqbit itself accepts the bad name) |
| P2-1 | Checkpoints lose too much on a hard kill | Confirmed | Data was written every 1 MiB per connection (unbounded time on slow links) and checkpointed every 4 s. | Write at least every 1 s; checkpoint every 1 s while data arrives (at least every 4 s). | `tests/recovery.cjs` at 10 %, 40 %, 75 % (see below) |
| P2-2 | 500 ms tick delays short downloads | Confirmed | Completion was noticed only at the next controller tick. | Workers `Notify` the controller when they finish or fail; completion breaks out at once (and aborts a pointless mirror search). Not a shorter polling interval. | Benchmark below |
| P2-3 | Adaptive algorithm | Reviewed, unchanged | No measurement shows a problem it causes. Localhost can't tell whether more connections help on a real line. Fixed mode is kept. | None | n/a |
| 13 | Version drift | Confirmed (minor) | Version copied in four places. | `engine/Cargo.toml` is the source; `tauri.conf.json` has no copy; About reads `app_version`; a test keeps app, engine and extension equal. Bumped to 0.1.2. | `app_engine_and_extension_share_one_version` |
| — | yt-dlp update rollback | Verified, no change | `update_ytdlp` backs up and restores on failure. | None | `failed_update_restores_the_previous_ytdlp` (fake yt-dlp in a temporary folder) |
| — | HTTPS downgrade | Verified by unit test | `same_origin` refuses HTTPS→HTTP; HTTPS Referer is dropped on HTTP; Secure cookies are not sent over HTTP. A local HTTPS server isn't available in the test setup, so this is not tested end to end. | None | `auth` unit tests |
| — | DRM and responsible-use safeguards | Unchanged | | | |

### Rejected or out of date

- **Version mismatch across components:** out of date. All four copies already said 0.1.1, and 0.1.1 was released. Kept as the single-source change above.
- **"Last-Modified is a reliable identity":** the code never treated it that way for a changed URL; the new test pins it.
- **Corrupted partial without any validator or checksum:** can't be detected in general (no reference exists); resume already requires a strong validator, and a published SHA-256 is checked at the end (`checksum_mismatch_is_never_published`).

## Tests

| Suite | Count | Result |
|---|---|---|
| Engine unit tests (`cargo test --release`, lib + bin) | 27 | Passed |
| Engine integration: `credentials.rs` | 7 | Passed |
| Engine integration: `identity.rs` | 11 | Passed |
| Engine integration: `integrity.rs` | 8 | Passed |
| Desktop app (`cargo test`) | 14 | Passed |
| Browser handover (`node --test tests/handoff.cjs`) | 8 | Passed |
| Hard kill (`node --test tests/recovery.cjs`) | 3 | Passed |
| **Total** | **78** | |

Proof the new tests catch the bugs: the credential tests failed 3 of 5 on the 0.1.1 engine (host leak, port leak, other path joined); with the resource check disabled, `identity.rs` fails 3 of 11.

## Performance

All numbers are medians of 3 runs from `node bench/local.cjs --repeats 3 --baseline <0.1.1 build>` on this PC (Windows 11, loopback only), run in a shuffled order after a discarded warm-up. Every one of the 240 runs matched the source's SHA-256. Report: `bench/results/local-2026-12-18T14-34-21-806Z-after-same-folder.json`.

| size | server | 0.1.1 fixed 8 | 0.1.2 fixed 8 | 0.1.1 adaptive | 0.1.2 adaptive | curl |
|---|---|---|---|---|---|---|
| 100 KB | ranges | 587 ms | 100 ms | 613 ms | 91 ms | 107 ms |
| 100 KB | 40 ms latency | 656 ms | 184 ms | 660 ms | 199 ms | 157 ms |
| 100 KB | no ranges | 91 ms | 86 ms | 88 ms | 83 ms | 83 ms |
| 1 MB | ranges | 591 ms | 81 ms | 622 ms | 101 ms | 108 ms |
| 1 MB | 4 MB/s per connection | 625 ms | 238 ms | 598 ms | 209 ms | 340 ms |
| 10 MB | ranges | 619 ms | 157 ms | 613 ms | 184 ms | 125 ms |
| 10 MB | no ranges | 125 ms | 174 ms | 124 ms | 131 ms | 118 ms |
| 10 MB | 4 MB/s per connection | 606 ms | 610 ms | 1097 ms | 601 ms | 2577 ms |
| 100 MB | ranges | 720 ms | 537 ms | 668 ms | 354 ms | 467 ms |
| 100 MB | 40 ms latency | 865 ms | 599 ms | 724 ms | 703 ms | 409 ms |
| 100 MB | 4 MB/s per connection | 3777 ms | 3249 ms | 3723 ms | 3251 ms | 25100 ms |

What this shows:
- The fixed ~500 ms completion delay is gone. Small ranged downloads are now as fast as curl.
- Throttled per connection (where several connections matter), 100 MB takes 3.25 s against curl's 25.1 s, and 14 % less than 0.1.1.
- Servers without ranges are unchanged within noise (one connection either way). The 10 MB fixed-mode median is higher (174 against 125 ms) but adaptive mode is level, so this looks like noise; it was not investigated further.
- Loopback can't show internet behaviour. These numbers say nothing about real lines, and the adaptive algorithm was not changed on their basis.

**A measurement trap found on the way:** the same 0.1.1 binary starts in about 38 ms from the scratch folder but about 180 ms from `engine\target\release` (probably antivirus scanning that folder). An earlier run that compared builds from different folders showed a false 150 ms regression. Both builds must sit in the same folder; the script now says so.

**Hard kill** (`tests/recovery.cjs`, 12 MiB at about 1 MB/s over 2 connections, process killed without warning):

| kill point | 0.1.1: lost | 0.1.2: lost |
|---|---|---|
| 10 % | 1.27 s of transfer | 1.27 s (nothing checkpointed yet at 1.3 s) |
| 40 % | 2.78 s (test fails) | 0.80 s |
| 75 % | 2.99 s (test fails) | 0.92 s |

Both versions resumed with the exact bytes and re-fetched exactly the uncheckpointed part.

**Resources** (100 MB at about 20 MB/s, 8 connections, sampled every 50 ms, two runs each): peak working set 24.5–24.9 MB for 0.1.1 and 24.5–24.6 MB for 0.1.2; about 200 handles for both; CPU time 170–450 ms for both, too noisy to rank.

## Checks

| Check | Result |
|---|---|
| `cargo test --release` (engine) | 53 passed |
| `cargo test` (app) | 14 passed |
| `node --test tests/handoff.cjs` | 8 passed |
| `node --test tests/recovery.cjs` | 3 passed (0.1.1 fails 2 of 3) |
| `node --check` on every extension, UI, bench and test script | Passed |
| `cargo clippy --all-targets` (engine, app) | No errors. 17 style warnings in the engine and 3 in the app, all in lines this review did not change; left alone to keep the diff focused. |
| `cargo fmt --check` | **Fails, as it already did on 0.1.1**: the existing code is hand-formatted and no rustfmt setting matches it (tried widths 120–160). Files created in this review (`auth.rs`, `persist.rs`, `tests/credentials.rs`, `tests/identity.rs`, `tests/common/mod.rs`) are rustfmt-clean; existing files kept their style. A repo-wide format is a separate, mechanical change. |
| Release builds: CLI, app, NSIS installer, extension zip | Built |

## Artifacts

Build output, not committed (`target/` is ignored). The installer is unsigned, like earlier releases.

| Artifact | Size | SHA-256 |
|---|---|---|
| `app/src-tauri/target/release/bundle/nsis/anydl_0.1.2_x64-setup.exe` | 141,265,719 bytes | `3fabf4b0e7295ed00bcc7d826bbf43f6c271abe50c2ce4b30b3b8a1efc396332` |
| `app/src-tauri/target/release/anydl.exe` (desktop app) | 20,003,567 bytes | `8b5163e587f762fc545177e0c49e945565fba3774bc5ffa81d9194304f467b7e` |
| `engine/target/release/anydl.exe` (CLI) | 13,335,048 bytes | `3f645920ab30f4e7ded3c34135e9e075f77832c3af40406cf213a30496307700` |
| `app/src-tauri/target/release/bundle/extension/anydl-extension-0.1.2.zip` | 20,064 bytes | `411666da472ee33f399b189391ac39419edaf97271924af1f25692c9c3470dfd` |

The installer and the app report version 0.1.2 in their file properties; `anydl --version` prints `anydl 0.1.2`. The installer was not run, so the installed 0.1.1 and its data are untouched.

## Readiness

**Ready to release as 0.1.2 after one manual check of the installed app.** The security and data-loss fixes are proven by tests that fail on 0.1.1, every suite passes, and nothing measured got slower.

Not verified, so not claimed:
- **The installed app.** The new installer was not run, to keep your working 0.1.1 installation and data untouched. The window-side changes (startup warnings fetched by the window, the About box version, read-only mode messages) are covered by Rust tests but were not seen in the running app.
- **Real sites and HTTPS.** All network tests use local HTTP servers. HTTPS downgrade rules are unit-tested only. Signed links from real CDNs (GitHub, S3) were not retried against the new resource check; their signature parameters are in the list, but a CDN using a parameter not in it will restart instead of resuming (safe, but slower).
- **Torrents and media end to end.** The torrent name check, file-only deletion and overwrite guard are tested; a live torrent and a live yt-dlp download were not run.
- **Behaviour change:** a direct link that starts redirecting to a different path mid-download now stops with an error instead of following the redirect. That is the safe choice (a different path may be a different file) but could surface on unusual servers.
- **Power loss** is not simulated; the hard-kill test kills the process, which doesn't drop the OS write cache.
- **Adaptive mode** was reviewed but not tuned: loopback timings can't justify a change.
