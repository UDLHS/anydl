# User guide

New here? Start with [Getting started](getting-started.md).

![The main window](images/main-window.png)

The screenshots in these guides use sample data.

## Add downloads

| To add | Do this |
|---|---|
| One link | Paste it into the box at the top right, or press **Ctrl+N** |
| Several links | Copy the text they are in and press **Ctrl+V** in the main window |
| A link you copied | Click **Download** in the pop-up (needs the clipboard watcher, in Options) |
| A browser download | Just click it, with the [extension](browser-extension.md) set up |
| A torrent | Paste the magnet link, press **Ctrl+O**, or drop the `.torrent` file on the window |
| All files on a website | Use the [Site Grabber](#site-grabber) |

## Watch a download

Double-click a running download to open its window.

![The progress window](images/download-progress.png)

- **Pause** stops it for now and **Resume** continues it.
- **Cancel download** stops it and deletes the partial file. It asks first above 10 MB.
- **Close** only closes the window. The download keeps going.

### What "Resume" means

anydl can continue a download after a restart only if the server allows it and can confirm the file hasn't changed. The window says which case you have:

| Resume says | Meaning |
|---|---|
| Yes | You can pause, close anydl or restart the PC and continue later |
| No usable byte range returned | The server only sends the whole file, over one connection. Pause works while anydl stays open and the server keeps the connection. Otherwise it starts over |
| Ranges available, but no strong file validator | The server can't prove the file is still the same. anydl starts over instead of risking a broken file |

Some servers also don't say how big the file is. The window then counts what has arrived and can't show a percentage or time left.

## Videos and music

Paste the link of the page, or use the download button on the video.

![Choosing a video quality](images/video-quality.png)

Pick a quality, or **MP3** or **M4A** for sound only. Playlists and galleries show a list to tick. The sizes are estimates.

A link to a single YouTube video shows its qualities after about a second. Playlists, live or age-restricted videos and other sites can take longer, because yt-dlp looks them up. yt-dlp gets the actual video links while you choose the quality and folder. If it needs longer, the window says "Reading video info" after you click **Start Download**.

The first video needs a few free programs, which anydl offers to install. See [Getting started](getting-started.md#5-videos-the-first-time). yt-dlp, the one that reads video sites, updates itself once a day.

## Torrents

anydl lists the files in the torrent. Untick what you don't want.

- Downloads go into a folder named after the torrent, inside the matching category.
- If a file or folder with that name already exists, anydl stops instead of writing over it.
- **Delete with file** removes only the torrent's own files.
- anydl uploads parts while it downloads and stops when the torrent is complete.
- Other people sharing the torrent can see your IP address.

To open magnet links with anydl from any program, use **Options → Torrents → Use anydl…** and choose anydl in the Windows window.

## Site Grabber

Use it to collect many files from one website, such as all the PDFs of a course.

1. Open **Grabber** (**Ctrl+G**) and enter the start page.
2. Choose how far to follow links and which file types you want.
3. Tick files in the list that comes back. The name filter helps with long lists.
4. Choose **Start Download** or **Download Later**.

It stays on that site unless you untick it, and stops at 500 pages unless you change the limit.

## Queue

**Download Later** puts a download in the queue. **Start Queue** runs it, and **Stop Queue** stops it. Options → **At the same time** sets how many downloads run together.

## Options

| Option | Meaning |
|---|---|
| Save files to | The main folder. With category folders on, files go into `Compressed`, `Documents`, `Music`, `Programs`, `Video` and `Images` inside it |
| Connections | The most connections per file. anydl finds the best number below it by itself |
| Speed limit | In KB/s for everything. 0 means no limit |
| Video quality | The quality chosen first for videos |
| Show a window when a download finishes | **Download complete**, with buttons to open the file or its folder. It waits while a film or game fills the screen. With this off, you see a short message in anydl instead |
| Closing the window keeps anydl running | Keeps it in the tray for the browser. To quit completely, right-click the tray icon and choose Exit |
| Media tools | Shows and installs the programs for videos and galleries |

## Keyboard

| Key | Action |
|---|---|
| Ctrl+N | Add a link |
| Ctrl+V | Add the links you copied |
| Ctrl+O | Open a `.torrent` file |
| Ctrl+G | Site Grabber |
| Ctrl+A | Select all |
| Enter | Open the selected file |
| Del | Delete the selected downloads |

Something not working? See [Troubleshooting](troubleshooting.md).
