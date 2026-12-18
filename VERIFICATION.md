# anydl reliability review

## What was verified

| Area | Check | Result |
|---|---|---|
| Engine library and CLI | 18 Rust unit tests covering parsing, validators, output publication and existing functionality | Passed |
| HTTP transfers | 8 integration tests using a local range server | Passed |
| Desktop | 3 Rust tests covering cookie scope, ownership of partial files, encrypted storage, receipt validation, replay rejection and recovery of the pending request | Passed |
| Browser handover | 8 Node tests using mocked Chrome events and Web Crypto | Passed |
| Abrupt shutdown | Terminated a release CLI child process after a nonzero checkpoint, then resumed against the same local server | Passed |
| Benchmark script | Two rounds each of curl, fixed 16 and adaptive mode against a 2 MiB local fixture | All six matched the independently calculated SHA-256 |

### File integrity

The regression test starts with a partial file from one URL and requests another file of the same name and size with no validators. The old bytes stay untouched. The new output matches the expected data byte for byte. A separate test confirms that an identical ETag from an unrelated URL does not authorize reuse.

The integration suite also covers a valid checkpoint, a position beyond the end of a segment, overlapping download names, cancellation and restart, changed ETags, incorrect range totals, missing range headers, HTTP 200 in response to a conditional range request, and HTTP 416. The last five cases must leave the final destination unpublished.

The abrupt shutdown test used 12 MiB of random data. The resumed file matched its SHA-256 and the server received requests for exactly the uncheckpointed portion, excluding the one-byte probe.

### Browser handover

Update the app and the extension together. Pair through **Help → Browser extension**. Browser cookies are off by default. Keep the pairing code private. An authenticated receipt means the desktop inbox saved a request. The user still decides whether to start the download.

Chrome can finish while the app is accepting a request, and a lost receipt can leave both a browser copy and a desktop prompt. Check browser history before retrying. An interrupted session can leave temporary plaintext cookie files until the next app launch. Paused jobs can retain encrypted login data and private download links may appear in history and resume metadata.

### Performance

For this small localhost fixture, median elapsed time was 0.123 s for curl, 0.676 s for fixed 16, and 0.681 s for adaptive mode. These two rounds verify the script and expose short-transfer overhead. They cannot establish internet throughput or rank anydl against IDM. The engine checks progress on a 500 ms timer. Measure completion latency separately before changing the adaptive algorithm.

### Second review (2026-12-18)

A second review of the changes above found four problems. Each is now fixed.

- **Signed links.** Resume no longer requires the same final URL. GitHub and S3 links change once they expire, while the file behind them stays the same. A sidecar now matches on the original link plus a strong validator, and `If-Range` still guards every request. New test: `refreshed_signed_url_resumes`. It failed before the fix and passes after it. Test data is now position-dependent, so bytes written at the wrong offset are detected.
- **Same-site redirects.** Credentials now follow a redirect when it stays on the same host and port. An HTTP-to-HTTPS upgrade also keeps them. Credentials are dropped once the link leaves the site. New test: `credentials_stay_on_one_site`.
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

A hard kill can still lose up to 1 MiB per connection plus about 4 s of data, because that much is buffered and not yet checkpointed.

## Remaining validation

- Run the installed app with a real paired browser, including browser restart, multiple simultaneous requests and login-required media.
- Test live torrent and media workflows, interrupted tool updates and rollback with a disposable tool directory.
- Exercise disk-full, disconnected external drive, file locks, sleep and wake, and power loss on a test machine. The process interruption test does not simulate a power cut.
- Measure sustained CPU, memory, disk and network use, and repeat controlled comparisons with IDM, aria2 and browsers. No adaptive tuning decision was made from localhost timings.

See [test commands](engine/README.md#reliability-checks) and [installation and recovery](app/README.md).
