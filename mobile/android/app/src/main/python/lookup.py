"""Finds the video or pictures behind a page. The engine downloads them."""

import concurrent.futures
import importlib.util
import io
import json
import os.path
import re
import urllib.parse

import yt_dlp
from yt_dlp.extractor.tiktok import TikTokBaseIE


class TikTokPhotoIE(TikTokBaseIE):
    """Picture posts, which yt-dlp doesn't support. It does fetch their data."""

    IE_NAME = "tiktok:photo"
    _VALID_URL = r"https?://(?:www\.)?tiktok\.com/@(?P<user>[\w.-]*)/photo/(?P<id>\d+)"

    def _real_extract(self, url):
        user, post_id = self._match_valid_url(url).group("user", "id")
        post, status = self._extract_web_data_and_status(self._create_url(user, post_id), post_id)
        images = ((post or {}).get("imagePost") or {}).get("images") or []
        links = [((i.get("imageURL") or {}).get("urlList") or [None])[0] for i in images]
        links = [link for link in links if link]
        if not links:
            raise yt_dlp.utils.ExtractorError(
                f"TikTok didn't show the pictures of this post (status {status}). It may be private.", expected=True)
        return {
            "id": post_id,
            "title": (post.get("desc") or "").strip() or f"TikTok {user} {post_id}",
            "url": links[0],
            "ext": "jpeg",
            "http_headers": {"Referer": "https://www.tiktok.com/"},
            "pictures": links,
            "uploader": user,
        }


class _Log:
    def debug(self, message):
        pass

    warning = error = debug


# The most videos of one list. A Mix never ends: YouTube shows 25 of it.
MOST, MIX = 200, 25


def _mix(url):
    """The link that opens a YouTube Mix, for any link to one, else None.

    Mixes have no playlist page, and "My Mix" (RDMM) opens only for its owner:
    the public Mix of the same video is used. The same as mix() in the engine.
    """
    parts = urllib.parse.urlparse(url)
    host = (parts.hostname or "").removeprefix("www.")
    if host not in ("youtube.com", "m.youtube.com", "music.youtube.com", "youtu.be"):
        return None
    query = {k: v[0] for k, v in urllib.parse.parse_qs(parts.query).items()}
    known = re.fullmatch(r"RD(?!CLAK)(?:(?:MM|AMVM)?([\w-]{11})|.*)", query.get("list", ""))
    if not known:
        return None
    for video in (known[1], query.get("v"), parts.path[1:]):
        if re.fullmatch(r"[\w-]{11}", video or ""):
            return f"https://www.youtube.com/watch?v={video}&list=RD{video}"
    return None


def look_up(url, cookies="", item=None):
    """JSON for the app: what was found and in which qualities, or an error.
    For a playlist or profile: its videos, each to be looked up in its turn.

    `cookies`: the user's sign-ins as a cookies.txt. yt-dlp sends each one only
    to the site it belongs to. `item`: this one of the videos of the page.
    """
    try:
        try:
            info, entries = _open(url, cookies, item)
        except Exception:
            # Watched from a list that isn't public: the video itself may be.
            if not re.search(r"youtu.*[?&]list=", url):
                raise
            info, entries = _open(url, cookies, item, alone=True)
        return json.dumps(_list(info, entries, url) if entries else _describe(info, url))
    except Exception as error:
        plain = _plain(str(error))
        return json.dumps({
            "error": plain, "details": str(error)[:600], "sign_in": plain == SIGN_IN,
            # The site may have changed, which a newer yt-dlp can know about.
            "outdated": plain == UNKNOWN,
            # Opening the page may show what it plays.
            "play": plain == NOTHING or plain in (UNKNOWN, NO_VIDEO) and "[generic]" in str(error),
        })


def _open(url, cookies, item, alone=False):
    """What yt-dlp says about a page, and its videos if there are several."""
    mix = None if alone else _mix(url)
    settings = {**_settings(cookies), "noplaylist": alone, "extract_flat": "in_playlist",
                "playlist_items": f"1:{MIX if mix else MOST}"}
    with yt_dlp.YoutubeDL(settings, auto_init=False) as ydl:
        # Ours first: the list ends with one that accepts every address.
        ydl.add_info_extractor(TikTokPhotoIE())
        ydl.add_default_info_extractors()
        info = ydl.extract_info(mix or url, download=False)
        for _ in range(3):
            if "entries" not in info:
                return info, []
            entries = _entries(info)[:MOST]
            if item is not None:
                entries, item = entries[item:item + 1], None
            if not entries:
                raise ValueError("no video in this list")
            if len(entries) > 1:
                return info, entries
            info = entries[0]
            if info.get("_type") in ("url", "url_transparent"):
                info = ydl.extract_info(info["url"], download=False, ie_key=info.get("ie_key"))
    raise ValueError("no video in this list")


def _entries(info):
    """A channel is a list of lists: videos, shorts and so on."""
    found, seen = [], set()
    for entry in info.get("entries") or []:
        if not entry or entry.get("live_status") in ("is_live", "is_upcoming"):
            continue
        for e in _entries(entry) if "entries" in entry else [entry]:
            # Videos that share one page have formats of their own.
            key = e.get("url") if "formats" not in e else id(e)
            if key not in seen:
                seen.add(key)
                found.append(e)
    return found


def _list(info, entries, url):
    page = info.get("webpage_url") or url
    items = []
    for i, e in enumerate(entries):
        alone = "formats" not in e and str(e.get("url")).startswith("http")
        items.append({
            "name": " ".join((e.get("title") or "").split())[:100].strip(),
            "source": e["url"] if alone else page,
            "item": None if alone else i,
            "length": int(e.get("duration") or 0),
            "thumb": _thumb(e),
        })
    title = " ".join((info.get("title") or "").split()) or "Playlist"
    return {"kind": "list", "source": page, "name": title[:100].strip(), "site": _site(info),
            "thumb": _thumb(info) or items[0]["thumb"], "items": items, "more": len(items) == MOST}


def look_up_played(seen, page, title, agent, cookies=""):
    """Like look_up(), for the addresses a web view loaded while `page` played.

    `seen`: a JSON list of {url, referer}. Many video servers only answer the
    player they belong to, so each is asked, and later downloaded, with the
    Referer and browser name it was played with.
    """
    def settings(item):
        # Each needs its own: yt-dlp reads the cookies like a file, once.
        return {**_settings(cookies), "http_headers": {
            "User-Agent": agent, "Referer": item["referer"] or _origin(page)}}

    items = json.loads(seen)[:12]
    with concurrent.futures.ThreadPoolExecutor(6) as pool:
        guesses = list(pool.map(lambda item: _guess(item["url"], settings(item)), items))
    trouble = None
    # Equals stay in the order the page asked for them.
    for _, item in sorted(zip(guesses, items), key=lambda g: g[0], reverse=True)[:4]:
        options, url = settings(item), item["url"]
        try:
            with yt_dlp.YoutubeDL(options, auto_init=False) as ydl:
                ydl.add_default_info_extractors()
                found = _describe(ydl.extract_info(url, download=False), page)
        except Exception as error:
            plain = _plain(str(error))
            if trouble is None and plain not in (NOTHING, NO_VIDEO, UNKNOWN, SIGN_IN):
                trouble = plain
            continue
        name = " ".join(title.split())[:100].strip()
        # The address of the stream stops working after a while; the page doesn't.
        return json.dumps({**found, "source": page, "name": name or found["name"],
                           "site": (urllib.parse.urlparse(page).hostname or "").removeprefix("www.")})
    return json.dumps({"error": trouble or NOT_PLAYED})


def _settings(cookies):
    settings = {
        "logger": _Log(),
        # Only the list of formats matters; the app picks one.
        "format": "b/bv/ba",
        "noplaylist": True,
        "socket_timeout": 20,
        "cachedir": False,
        "playlist_items": "1",
    }
    if cookies:
        settings["cookiefile"] = io.StringIO("# Netscape HTTP Cookie File\n" + cookies)
    return settings


def _origin(link):
    parts = urllib.parse.urlparse(link)
    return f"{parts.scheme}://{parts.netloc}/"


def _guess(url, options):
    """How likely this is the video: the list of all qualities, then one
    quality (the longer the better, as ads are short), then a plain file."""
    if not re.search(r"\.(m3u8|mpd)\b", url, re.I):
        return 0, 0
    try:
        with yt_dlp.YoutubeDL({**options, "socket_timeout": 8}, auto_init=False) as ydl:
            request = yt_dlp.networking.Request(url, headers=options["http_headers"])
            with ydl.urlopen(request) as answer:
                text = answer.read(2 << 20).decode("utf-8", "replace")
    except Exception:
        return 1, 0
    if "#EXT-X-STREAM-INF" in text or "<MPD" in text:
        return 3, 0
    return 2, sum(float(s) for s in re.findall(r"#EXTINF:\s*(\d+(?:\.\d+)?)", text))


def try_out():
    """Raises if this yt-dlp doesn't fit. Without the internet."""
    with yt_dlp.YoutubeDL({"logger": _Log(), "cachedir": False}, auto_init=False) as ydl:
        ydl.add_info_extractor(TikTokPhotoIE())
        ydl.add_default_info_extractors()
        # yt-dlp only works with some versions of curl_cffi, which TikTok needs.
        if importlib.util.find_spec("curl_cffi") and not ydl._get_available_impersonate_targets():
            raise ImportError("this yt-dlp can't use curl_cffi")
    for name in ("_extract_web_data_and_status", "_create_url"):
        getattr(TikTokPhotoIE, name)


SIGN_IN = "The site only shows this to people who are signed in."
BUSY = "YouTube is refusing this network for now, because of too many requests. Try again later, or switch between Wi-Fi and mobile data."
UNKNOWN = "The site didn't give the video. Try again in a moment."
NOTHING = "There is no video or file at this link."
NO_VIDEO = "There is no video in this post."
NOT_PLAYED = "anydl didn't find a video on this page. Look at the page, play the video, then tap Download."


def _plain(text):
    """yt-dlp's errors are for programmers. These are for everybody."""
    low = text.lower()

    def has(*words):
        return any(word in low for word in words)

    if has("copy-protected", "live stream", "a way anydl can't"):
        return text
    if has("drm"):
        return "This video is copy-protected, and anydl doesn't break that."
    if has("getaddrinfo", "timed out", "connection", "unreachable", "network", "resolve host"):
        return "Couldn't reach the site. Check your internet and try again."
    if has("not a bot"):
        return BUSY
    if has("private", "log in", "login", "logged-in", "logged in", "sign in", "cookies", "permission", "authentication"):
        return SIGN_IN
    if has("unsupported url"):
        return NOTHING
    if has("no video", "no formats", "no media"):
        return NO_VIDEO
    if has("not available", "unavailable", "removed", "deleted", "404"):
        return "This was removed, or it isn't available in your country."
    return UNKNOWN


def _describe(info, url):
    if info.get("_has_drm"):
        raise ValueError("This video is copy-protected, and anydl doesn't break that.")
    if info.get("live_status") in ("is_live", "is_upcoming") or info.get("is_live"):
        raise ValueError("This is a live stream. anydl can download it when it has ended.")
    title = " ".join((info.get("title") or "").split()) or "video"
    found = {
        "source": info.get("webpage_url") or url,
        "name": title[:100].strip(),
        "site": _site(info),
        "length": int(info.get("duration") or 0),
    }
    if info.get("pictures"):
        return {**found, "kind": "photos", "parts": _pictures(info), "thumb": info["pictures"][0]}
    options = _options(info)
    if not options:
        raise ValueError("This site sends the video in a way anydl can't download yet.")
    return {**found, "kind": "media", "options": options, "thumb": _thumb(info)}


def _site(info):
    name = info.get("extractor_key") or ""
    if name == "Generic":
        host = urllib.parse.urlparse(info.get("webpage_url") or "").hostname or ""
        return host.removeprefix("www.")
    return {"Youtube": "YouTube", "Twitter": "X"}.get(name) or info.get("extractor", name).split(":")[0].replace("tiktok", "TikTok").replace("youtube", "YouTube")


def _thumb(info):
    """Big enough for the app, small enough for mobile data."""
    known = [t for t in info.get("thumbnails") or [] if t.get("url") and 300 <= (t.get("width") or 0) <= 800]
    return min(known, key=lambda t: t["width"])["url"] if known else info.get("thumbnail") or ""


def _pieces(f):
    """How the engine gets a video that comes as many small files: "playlist"
    (HLS), or the links (DASH). None if it can't.
    """
    # Rare extras that only yt-dlp's own downloader knows.
    if f.get("hls_aes") or f.get("extra_param_to_segment_url"):
        return None
    protocol = f.get("protocol") or ""
    if protocol in ("m3u8", "m3u8_native"):
        return "playlist"
    fragments = f.get("fragments")
    if protocol != "http_dash_segments" or not isinstance(fragments, list) or not fragments:
        return None
    base = f.get("fragment_base_url") or f["url"]
    return {"list": [p.get("url") or urllib.parse.urljoin(base, p["path"]) for p in fragments]}


def _options(info):
    """One choice per picture size, best first, then the sound alone.

    Android puts H.264 or H.265 and AAC into an MP4, so video without sound,
    and video in pieces, counts only in those formats.
    """
    formats = []
    for f in info.get("formats") or [info]:
        if not f.get("url") or f.get("has_drm"):
            continue
        plain = (f.get("protocol") or urllib.parse.urlparse(f["url"]).scheme) in ("http", "https")
        pieces = None if plain else _pieces(f)
        if plain or pieces and f.get("ext") in ("mp4", "m4a"):
            formats.append({**f, "pieces": pieces})
    seconds = info.get("duration") or 0

    def h264(f):
        return (f.get("vcodec") or "").startswith(("avc", "h264"))

    def fits(f):
        """Whether Android can put it into an MP4. Unknown ones get a chance."""
        return (f.get("vcodec") or "avc").startswith(("avc", "h264", "hvc", "hev", "h265", "none")) \
            and (f.get("acodec") or "mp4a").startswith(("mp4a", "aac", "none"))

    def size(f):
        # Sound in pieces often comes without its size. It is about this.
        rate = f.get("tbr") or (128 if f["pieces"] and f.get("vcodec") == "none" else 0)
        return int(f.get("filesize") or f.get("filesize_approx") or rate * 125 * seconds)

    def part(f):
        found = {
            "url": f["url"],
            "ext": f.get("ext") or "mp4",
            "headers": f.get("http_headers") or {},
            "cookies": f.get("cookies"),
            "chunk": (f.get("downloader_options") or {}).get("http_chunk_size"),
            "size": size(f),
        }
        return {**found, "pieces": f["pieces"]} if f["pieces"] else found

    # yt-dlp lists the best last. A plain file is quicker than pieces.
    sounds = [
        f for f in formats if f.get("vcodec") == "none" and f.get("acodec") != "none"
        and (fits(f) if f["pieces"] else f.get("ext") == "m4a")
    ]
    sound = max(enumerate(sounds), key=lambda s: (not s[1]["pieces"], s[0]))[1] if sounds else None
    best = {}
    for f in formats:
        if f.get("vcodec") == "none" or f.get("ext") in ("mhtml", "jpg", "jpeg", "png", "webp"):
            continue
        alone = f.get("acodec") == "none"
        if f["pieces"] and not fits(f) or not f["pieces"] and alone and not (h264(f) and f.get("ext") == "mp4"):
            continue
        # Upright videos are named by their width, as everywhere else.
        lines = min((n for n in (f.get("height"), f.get("width")) if n), default=0)
        # H.264 plays on every phone; between equals the later one is better.
        rank = (h264(f), not (alone and not sound), not f["pieces"])
        if lines not in best or rank >= best[lines][0]:
            best[lines] = (rank, [f, sound] if alone and sound else [f])
    if len(best) > 1:
        best.pop(0, None)
    options = []
    for lines, (_, chosen) in sorted(best.items(), reverse=True):
        sizes = [size(f) for f in chosen]
        options.append({
            "label": f"{lines}p" if lines else "Video",
            "lines": lines,
            "ext": "mp4" if len(chosen) == 2 or chosen[0]["pieces"] else chosen[0].get("ext") or "mp4",
            "size": sum(sizes) if all(sizes) else 0,
            "parts": [part(f) for f in chosen],
        })
    if sound:
        options.append({
            "label": "Sound only", "lines": -1, "ext": "m4a", "size": size(sound), "parts": [part(sound)],
        })
    return options


def _pictures(info):
    parts = []
    for link in info["pictures"]:
        ext = os.path.splitext(urllib.parse.urlparse(link).path)[1].lstrip(".").lower()
        parts.append({
            "url": link,
            "ext": ext if ext in ("jpg", "jpeg", "png", "webp", "heic") else "jpeg",
            "headers": info.get("http_headers") or {},
        })
    return parts
