# Getting started

You need 64-bit Windows 10 or 11. anydl installs for your Windows account only and doesn't ask for admin rights.

## 1. Install the app

1. Open the [latest release](https://github.com/UDLHS/anydl/releases/latest) and download `anydl_<version>_x64-setup.exe`.
2. Check the file. The installer isn't code-signed yet, so compare its SHA-256 with the one on the release page:

   ```powershell
   Get-FileHash "$env:USERPROFILE\Downloads\anydl_0.1.14_x64-setup.exe"
   ```

3. Run it. If Windows shows "Windows protected your PC" and the SHA-256 matched, choose **More info → Run anyway**.
4. Start **anydl** from the Start menu.

## 2. Answer the first questions

![The welcome window](images/welcome.png)

All three are ticked for you. Untick what you don't want, then click **Save and continue**. Nothing is on before that, and you can change them later in **Options**.

| Choice | What it does |
|---|---|
| Watch the clipboard for links | Offers to download when you copy a link |
| Start with Windows | Keeps anydl ready in the tray, so browser downloads can go to it |
| Open a port on the router for torrents (UPnP) | Lets more people connect to you. Torrents work without it |

Keep **Start with Windows** ticked if you use the browser extension, because the extension can only hand over downloads while anydl is running.

## 3. Set up the browser extension

This takes about two minutes and makes Chrome, Edge or Brave send downloads to anydl. Follow [Browser extension](browser-extension.md).

You can skip it and paste links into anydl yourself.

## 4. Download something

Paste a link into the box at the top right and click **Download**. anydl shows what it found:

![Download File Info](images/download-file-info.png)

Change the name, folder or category if you like, then choose **Start Download**. **Download Later** puts it in the queue instead.

## 5. Videos, the first time

The first time you open a video or gallery link, anydl lists the programs it needs (yt-dlp, FFmpeg, Deno, gallery-dl) with their sizes and licenses. Click **Install** once. They come from their official release pages, and each file is checked before it is used. Files and torrents don't need them.

## Update

From 0.1.12 on, anydl updates itself while its window is closed and nothing downloads, or when you exit it. A banner at the top of the window also tells you about a new version: click **Update now** to have it at once. To look for one yourself, use **Check now** in Options.

From an older version, or if you turned this off: download the new installer and run it over the old version. Your downloads, settings and pairing stay. Then check the extension, as described in [After an update](browser-extension.md#after-an-update).

## Uninstall

Use **Settings → Apps** in Windows. Your downloaded files stay. Tick **Delete the application data** if you also want the download list, settings and media tools removed. Remove the extension in `chrome://extensions`.

Next: the [user guide](user-guide.md).
