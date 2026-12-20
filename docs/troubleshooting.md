# Troubleshooting

For messages in the extension's popup, see [Browser extension](browser-extension.md#if-something-is-wrong).

## Chrome still downloads the file itself

1. Check that anydl is running. Look for its icon in the tray.
2. Open the extension popup. It must say **Connected**, and **Take over browser downloads** must be ticked.
3. Some downloads stay in the browser on purpose: those started by sending a form, files the browser marks as dangerous, and `.torrent` files. Right-click the link and choose **Download with anydl** to try it in anydl.

## The site asks for a login (401 or 403)

1. Sign in to the site in your browser.
2. Check that **Use my browser logins** is ticked in the popup.
3. Start the download again from the page, not from an old link in anydl's list. Logins and links can expire.

Pasting the link into anydl doesn't include your login. Click the download in the browser instead.

## The server answers 407

- **The message mentions a proxy:** your network's proxy needs a login. Check your Windows proxy settings.
- **The server rejected both requests:** open the page again in Chrome, sign in if it asks, and start the download from there.

For Moodle course files, anydl checks the file before it takes the download. If your login has expired or the site takes more than 3 seconds to answer, Chrome keeps the download.

## The download is slow

Look at the connections in the progress window.

- **One connection** and Resume isn't **Yes**: the server only allows this. The browser would get about the same speed.
- **Several connections** but still slow: your internet line or the server is the limit. Check that **Speed limit** in Options is 0.

## It won't resume, or the size is missing

That depends on the server. See [What "Resume" means](user-guide.md#what-resume-means). The grey line under the progress bar shows exactly what the server answered.

## A video doesn't work

1. Open **Options → Media tools** and check that all tools are installed.
2. Click **Check now** next to yt-dlp. Video sites change often, and an old yt-dlp stops working.
3. If the video is private or needs an account, use the button on the video in your browser, so your login is used.

Netflix, Spotify and other copy-protected (DRM) services don't work, and won't be added.

## The browser sent downloads but nothing opened

Click **Browser requests** at the bottom of the anydl window. Requests you haven't answered wait there.

## My download list was reset

If the list file is damaged, anydl restores the last good copy and keeps the damaged one as `*.broken-<time>.json` in `%APPDATA%\dev.anydl.desktop`.

## Report a problem

[Open an issue](https://github.com/UDLHS/anydl/issues) with the anydl version (**Help → About anydl**), what you did, and what happened. A screenshot of the progress window helps, because it shows the server's answer.

**Leave out** your pairing code, cookies and private links. Report security problems as described in [SECURITY.md](../SECURITY.md).
