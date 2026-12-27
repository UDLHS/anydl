# Browser extension

The extension works in Chrome, Edge and Brave. It sends downloads, videos and magnet links to the anydl app on your PC. It isn't in the Chrome Web Store, so you load it from the folder the installer put on your PC.

## Set it up

**Before you start,** install anydl and leave it running.

### Load the extension

1. Open `chrome://extensions` (in Edge `edge://extensions`, in Brave `brave://extensions`).
2. Turn on **Developer mode**.
3. Click **Load unpacked**.
4. Paste this into the address bar of the folder window, press Enter, and choose **Select Folder**:

   ```
   %LOCALAPPDATA%\anydl\extension
   ```

5. Pin anydl: click the puzzle icon next to the address bar, then the pin next to anydl.

### Pair it with the app

Pairing makes sure that only your extension can send downloads to anydl.

1. In anydl, open **Help → Browser extension** and copy the private code.
2. Click the anydl icon in the browser and open **Pair with desktop app**.
3. Paste the code and click **Pair**.

The popup should now say **Connected** and the version:

<img src="images/extension-popup.png" alt="The extension popup, connected" width="290">

Keep the code private. Anyone who has it and can run programs on your PC could send downloads to anydl.

### Try it

Click any ordinary download link. anydl opens **Download File Info** with the name already filled in. Choose **Start Download**.

## What it does

- **Browser downloads open in anydl.** Chrome's own "Save As" window stays away. Chrome keeps its copy on hold until anydl receives data, so if anydl can't get the file at the start, Chrome carries on with it.
- **Download button on videos.** Hover over a video, or play it, and the button appears at its top right corner. On YouTube it opens a list of qualities and audio formats. On other sites, let the video play for a few seconds first, so anydl can see where it comes from.
- **Playlists.** On a YouTube playlist you also get **Whole playlist** or **Download playlist**, and tick the videos you want in anydl.
- **Right-click menu.** **Download with anydl** works on links, videos, images and pages.
- **Magnet links** go to anydl while it is running.
- **Your logins work.** Files from sites you are signed in to just download, with nothing to sign in to in anydl.

When anydl isn't running, the browser downloads as usual.

These stay in the browser on purpose: downloads started by sending a form, downloads the browser marks as dangerous, and `.torrent` files and video playlists (`.m3u8`, `.mpd`) that the browser itself starts downloading. You can still send a link to anydl with the right-click menu.

## Settings in the popup

| Setting | Turn it off if |
|---|---|
| Download button on videos | you don't want the button on pages |
| Take over browser downloads | you want the browser to keep its downloads and only use the buttons |
| Use my browser logins | you don't want site cookies passed to anydl. Files that need a login will then fail |

What the extension reads and where it goes is described in [PRIVACY.md](../PRIVACY.md#the-browser-extension).

## After an update

The app and the extension must be the same version. The installer updates the extension's folder, and the browser normally picks it up at its next start.

1. Open the popup. **Connected** with the new version means you are done.
2. If it says **Update needed**, open `chrome://extensions` and click the reload icon on the anydl card.
3. Refresh any video pages that were already open.

**Coming from 0.1.1 or older:** do step 2 once by hand.

## If something is wrong

| The popup or page says | What to do |
|---|---|
| **Disconnected** | Start anydl. If it is running, copy the code again from **Help → Browser extension** and pair again |
| **Update needed** | Reload the extension. If it comes back, open **Details** on the anydl card and check that **Loaded from** is `%LOCALAPPDATA%\anydl\extension` (shown as `C:\Users\<you>\AppData\Local\anydl\extension`). If it is another folder, remove the extension and load the right one, then pair again |
| **anydl not running** on the video button | Start anydl and click again |
| Chrome still opens **Save As** | Check that the popup says **Connected** and that **Take over browser downloads** is ticked |

More help: [Troubleshooting](troubleshooting.md).
