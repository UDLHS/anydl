# Privacy

anydl has no accounts, no ads, no analytics and no telemetry. The developer receives nothing from your copy of anydl and runs no server that it talks to. What anydl knows stays on your PC or phone, except for the connections needed to download what you ask for.

This page covers [Windows](#windows), the [browser extension](#the-browser-extension) and [Android](#android).

## Windows

### What anydl stores on your PC

| What | Where | How to remove it |
|---|---|---|
| Download list: links, file names, folders, the page a download came from | `%APPDATA%\dev.anydl.desktop\downloads.json` (and a `.bak` copy) | Delete the downloads in anydl |
| Settings | `%APPDATA%\dev.anydl.desktop\settings.json` | Uninstall and tick "Delete the application data" |
| Browser pairing key, encrypted by Windows for your account | `%APPDATA%\dev.anydl.desktop` | Same |
| Browser login cookies for a download sent from the browser, encrypted | `%APPDATA%\dev.anydl.desktop\cookies` | Removed when the download finishes or you delete it |
| Opened `.torrent` files, and addresses of torrent network nodes | `%APPDATA%\dev.anydl.desktop\torrents` and `torrent` | Same as settings |
| Media tools, if you installed them | `%LOCALAPPDATA%\dev.anydl.desktop\tools` | Same as settings |
| Server names and the connection count that worked best | `%LOCALAPPDATA%\anydl\hosts.json` | Delete the file |
| The site's address (such as `https://example.com/`), as the internet mark that browsers also add | Inside each downloaded file | File > Properties > Unblock |

### Things you choose

anydl asks about these when it first starts. All three are ticked for you, but nothing is on until you click **Save and continue**, so untick what you don't want. You can change them later in Options.

- **Clipboard:** anydl reads text you copy to see whether it is a download link. The text isn't saved or sent.
- **Start with Windows.**
- **Router port for torrents (UPnP):** asks your router to let other people's torrent apps connect to you on port 47322.

## The browser extension

The extension needs wide permissions because a download can start on any site. It uses them like this:

- It notices media addresses loaded by the page you are on, so it can offer them if the page link itself doesn't work. They are kept in memory for that tab only and go to anydl only when you press a download button.
- On YouTube the video menu reads the current player's title, video ID, resolutions and available size estimates on the page. Opening the menu makes no network requests. Selecting a format passes these details to anydl for confirmation.
- When Chrome starts a supported download, the extension passes its link, page address, filename and known size to anydl for confirmation. You can turn this off in the popup.
- **Your browser logins are used for the downloads you send to anydl**, so a site you are signed in to doesn't ask again. The extension reads only the cookies of that download link and its page, only when a download is handed over, and sends them, with your browser's name and version (its User-Agent), only to anydl on your PC. anydl then shows them to the site they belong to, as your browser would. To stop this, untick "Use my browser logins" in the popup.

For ordinary browser downloads the extension sends the download URL's matching cookies. It briefly remembers up to 256 non-GET request URLs in memory to avoid repeating form submissions. It never reads form bodies. The app records the response status, byte counts, range information and validator availability with the job. The diagnostics exclude cookie values and raw ETags.

The extension talks to anydl on your own PC (`127.0.0.1`). Messages are encrypted with the pairing key. If the app reports a later transfer failure, the extension may ask Chrome to retry the original GET.

anydl sends cookies only to the sites they belong to. yt-dlp and gallery-dl can only read cookies from a plain text file, so anydl writes a temporary one while they run and deletes it afterwards. If your PC crashes in between, the file is deleted the next time anydl starts.

## Who anydl for Windows connects to

- **The sites you download from.** They see your IP address, as they do with a browser. For a large file anydl may also ask the site for its list of mirrors and use them.
- **GitHub,** when you install the media tools, and once a day after that so yt-dlp can check for a newer version of itself. If you don't install yt-dlp, there is no daily check for it.
- **GitHub, for new versions of anydl,** when it starts and once a day. GitHub sees your IP address, and nothing about your downloads is sent. To stop this, untick **Keep anydl up to date by itself** in Options.
- **Other people, when you use torrents.** Everyone sharing the same torrent, the trackers and the public torrent network (DHT) can see your IP address and which torrent you are downloading. anydl uploads parts of the files while it downloads, and stops when the download is complete.

The window is drawn by Microsoft Edge WebView2, which is part of Windows and follows Microsoft's own privacy settings.

## Android

### What anydl stores on your phone

Everything except your downloads is in the app's own storage, which Android keeps closed to other apps. anydl is left out of Android's backups. Uninstalling the app removes all of it, but not your downloads.

| What | How to remove it |
|---|---|
| Your downloads, in `Download/anydl`. Other apps that may read your files can see them | Remove a download and choose **Delete the file too** |
| Download list: links, file names, the site and a small picture | Remove the download, or use **Clear the finished list** in Settings |
| For a video or picture that isn't finished: the request headers and cookies its server asks for. These can include login cookies | Removed when the download finishes or you remove it |
| Parts of unfinished videos | Same |
| `.torrent` files you opened, and addresses of torrent network nodes | Uninstall, or clear the app's storage in Android's settings |
| Server names and the connection count that worked best | Same |
| Settings, and the addresses of the sites you signed in to | Change them in Settings, or sign out |
| Cookies and other data of web pages opened in anydl, kept by Android's web view | Signing out removes that site's cookies. Signing out of the last site removes all cookies. If you never signed in, clear the app's storage |
| Newer versions of yt-dlp, and a new version of anydl until it is installed | Uninstall, or clear the app's storage |

### Sign-ins

You sign in on the site's own page, inside anydl. The password goes to the site, and anydl doesn't read or save it. The site's cookies stay in the web view, and in the list only for unfinished videos and pictures, as the table says. anydl uses them to look up and download what you ask for, and sends each one only to the site it belongs to.

### Copied links

When you open anydl, it can offer to download a link you copied. On Android 12 and newer, it only asks Android whether the copied text looks like a link, and reads the text when you tap **Download** or **Paste**. On Android 11, it has to read the text to find out. The text isn't sent anywhere unless you download the link. You can turn this off with **Offer copied links** in Settings.

### Who the app connects to

- **The sites you download from,** including the servers that hold their videos and preview pictures. They see your IP address, as they do with a browser. For a large file anydl may also ask the site for its list of mirrors and use them.
- **Whatever a web page loads.** If yt-dlp finds nothing on a page, anydl opens the page out of sight for up to 25 seconds, without sound, to see which video it plays. The page then works as in a browser: it can load ads and trackers and set cookies. The same is true for pages you open in anydl's own browser.
- **PyPI** (`pypi.org` and `files.pythonhosted.org`), where yt-dlp is published. anydl looks for a newer version at most once a day, when a site fails in a way that suggests yt-dlp is too old, and when you tap **Check**. With **Only on Wi-Fi** on, it does the first two only on Wi-Fi.
- **GitHub,** once a day when you open anydl, to look for a new version of the app. GitHub sees your IP address, and nothing about your downloads is sent. To stop this, turn off **Keep anydl up to date** in Settings.
- **Other people, when you use torrents.** It is the same as on Windows: everyone sharing the torrent, the trackers and the DHT network can see your IP address and which torrent you are downloading, and anydl uploads parts while it downloads. The app never asks your router to open a port.

Web pages are drawn by Android System WebView, which is made by Google and part of Android.

### What the app may do on your phone

- **Notifications:** shows progress, and tells you when a download is done.
- **Run without battery limits:** only if you allow **Never stop downloads** in Settings.
- **Network state:** to know whether you are on Wi-Fi.
- **Install apps:** only for anydl's own updates, and only if you allow it.

It doesn't ask for your location, contacts, camera, microphone, or access to your other files.

## Questions

Open an issue at https://github.com/UDLHS/anydl/issues. Please don't post cookies, the pairing code or private links there.
