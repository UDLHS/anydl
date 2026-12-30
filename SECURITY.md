# Security

## Supported versions

Only the newest release gets security fixes. Please update before reporting.

## Reporting a problem

Please report security problems privately, not in a public issue: open the repository's **Security** tab and choose **Report a vulnerability** (https://github.com/UDLHS/anydl/security/advisories/new). If that page isn't available, open an issue that only says you have a security report, without any details.

Include the anydl version, what happens, and the steps to repeat it. **Leave out** real cookies, the browser pairing code, passwords and private download links.

This is a small project maintained in spare time. Expect a first answer within about a week. Please give us a chance to release a fix before you publish the details.

## What matters most

- Cookies or login headers reaching a server they don't belong to.
- Another program or a web page controlling anydl without being paired.
- A download or torrent writing outside its folder, or over files that aren't its own.
- A media tool being installed without its checksum matching.
- A web page making anydl run a program, or making a program look like a video.
- Text or addresses from a site running as code in anydl's window.

## How anydl protects you

The checks for names, sizes and the internet mark are in [`engine/src/safety.rs`](engine/src/safety.rs). Use them for everything that comes from a site or a torrent.

## What anydl can't protect you from

- A program you download can still be harmful. anydl marks it so that Windows checks it, but doesn't scan it.
- The installer isn't signed yet, so Windows can't confirm who made it. Download it only from this repository's releases, and compare its SHA-256 with the one in the release notes.
- yt-dlp updates itself from its own releases, because sites change often. anydl trusts that project.
- Programs that already run under your Windows account can read what you can, including anydl's files.

Problems in yt-dlp, FFmpeg, Deno or gallery-dl themselves should go to those projects.
