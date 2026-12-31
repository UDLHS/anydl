"""Which formats are offered. Run: python -m unittest discover mobile/android/tests"""

import json
import pathlib
import sys
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

sys.path.insert(0, str(pathlib.Path(__file__).parents[1] / "app/src/main/python"))
import lookup

AVC, AAC = "avc1.64001f", "mp4a.40.2"


def form(protocol, vcodec, acodec, height=None, ext="mp4", **more):
    return {"url": f"https://a.example/{protocol}/{vcodec}/{acodec}/{height}", "protocol": protocol, "vcodec": vcodec,
            "acodec": acodec, "height": height, "ext": ext, **more}


def offered(*formats, **info):
    found = lookup._describe({"title": "t", "duration": 100, "extractor": "x", "formats": list(formats), **info}, "https://a.example")
    return {o["label"]: o for o in found["options"]}


class Lookup(unittest.TestCase):
    def test_every_link_to_a_mix_opens_the_public_one(self):
        site = "https://www.youtube.com/"
        for link in (f"{site}playlist?list=RDabc_DEF-123&si=x", f"{site}playlist?list=RDMMabc_DEF-123", f"{site}playlist?list=RDAMVMabc_DEF-123",
                     f"{site}watch?v=abc_DEF-123&list=RDMM&start_radio=1", "https://youtu.be/abc_DEF-123?list=RDEMxyz"):
            self.assertEqual(lookup._mix(link), f"{site}watch?v=abc_DEF-123&list=RDabc_DEF-123", link)
        for other in (f"{site}playlist?list=PL1", f"{site}playlist?list=RDCLAK5uy_abc_DEF-123", f"{site}watch?v=abc_DEF-123",
                      f"{site}playlist?list=RDEMxyz", "https://notyoutube.com/playlist?list=RDabc_DEF-123"):
            self.assertIsNone(lookup._mix(other), other)

    def test_a_list(self):
        def video(n, **more):
            return {"_type": "url", "url": f"https://a.example/{n}", "ie_key": "X", "title": f" Video\n{n} ", "duration": 61.5, **more}

        both = [{"title": "Part", "formats": [form("https", AVC, AAC, 360)]} for _ in range(2)]
        # A channel: videos, one of them live, and shorts, one of them again.
        info = {"title": "Me", "extractor": "youtube:tab", "webpage_url": "https://a.example/me", "entries": [
            {"entries": [video(1), video(2, live_status="is_live"), None]}, {"entries": [video(3, title=None), video(1)]}, *both]}
        got = lookup._list(info, lookup._entries(info), "https://a.example")
        json.dumps(got)
        self.assertEqual((got["name"], got["site"], got["more"]), ("Me", "YouTube", False))
        self.assertEqual([(i["name"], i["source"], i["item"], i["length"]) for i in got["items"]], [
            ("Video 1", "https://a.example/1", None, 61), ("", "https://a.example/3", None, 61),
            ("Part", "https://a.example/me", 2, 0), ("Part", "https://a.example/me", 3, 0)])

    def test_hls(self):
        got = offered(form("m3u8_native", AVC, AAC, 480, tbr=800), form("m3u8_native", AVC, AAC, 720))
        self.assertEqual(list(got), ["720p", "480p"])
        part, = got["480p"]["parts"]
        self.assertEqual((part["pieces"], part["size"], got["480p"]["ext"]), ("playlist", 10_000_000, "mp4"))
        json.dumps(got)

    def test_separate_sound(self):
        got = offered(form("m3u8_native", "none", None), form("m3u8_native", AVC, "none", 720))
        self.assertEqual([p["pieces"] for p in got["720p"]["parts"]], ["playlist", "playlist"])
        self.assertEqual((got["Sound only"]["ext"], len(got["Sound only"]["parts"])), ("m4a", 1))

    def test_dash(self):
        pieces = [{"path": "v/0.m4v"}, {"path": "v/1.m4v", "duration": 4}, {"url": "https://b.example/2"}]
        got = offered(form("http_dash_segments", AVC, "none", 720, fragments=pieces, fragment_base_url="https://a.example/x/./"))
        self.assertEqual(got["720p"]["parts"][0]["pieces"]["list"],
                         ["https://a.example/x/v/0.m4v", "https://a.example/x/v/1.m4v", "https://b.example/2"])

    def test_a_plain_file_is_preferred(self):
        got = offered(
            form("https", "none", AAC, ext="m4a"), form("https", AVC, "none", 1080), form("https", AVC, AAC, 360),
            form("m3u8_native", "none", AAC), form("m3u8_native", AVC, AAC, 1080), form("m3u8_native", AVC, AAC, 360))
        self.assertFalse([p for o in got.values() for p in o["parts"] if "pieces" in p])

    def test_h264_comes_before_a_plain_file(self):
        got = offered(form("m3u8_native", AVC, AAC, 720), form("https", "vp9", AAC, 720, ext="webm"))
        self.assertEqual(got["720p"]["parts"][0]["pieces"], "playlist")

    def test_what_android_cannot_put_together(self):
        for bad in (form("m3u8_native", "vp09.00", AAC, 720), form("m3u8_native", AVC, "ec-3", 720), form("ism", AVC, AAC, 720),
                    form("m3u8_native", AVC, AAC, 720, hls_aes={"key": "1"}), form("http_dash_segments", AVC, AAC, 720, fragments=lambda c: [])):
            with self.assertRaisesRegex(ValueError, "a way anydl can't"):
                offered(bad)

    def test_live(self):
        with self.assertRaisesRegex(ValueError, "live stream"):
            offered(form("m3u8_native", AVC, AAC, 720), is_live=True)


class Played(unittest.TestCase):
    """A video server that only answers its own player."""

    FILES = {
        "/ad.m3u8": "#EXTM3U\n#EXT-X-TARGETDURATION:9\n#EXTINF:9,\na.ts\n#EXT-X-ENDLIST\n",
        "/long.m3u8": "#EXTM3U\n#EXT-X-TARGETDURATION:9\n" + "#EXTINF:9,\na.ts\n" * 50 + "#EXT-X-ENDLIST\n",
        "/all.m3u8": "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=2000000,RESOLUTION=1280x720\nlong.m3u8\n"
                     "#EXT-X-STREAM-INF:BANDWIDTH=900000,RESOLUTION=640x360\nlong.m3u8?low\n",
        "/drm.m3u8": '#EXTM3U\n#EXT-X-TARGETDURATION:9\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI="skd://1",KEYFORMAT="com.apple.streamingkeydelivery"\n#EXTINF:9,\na.ts\n#EXT-X-ENDLIST\n',
    }

    @classmethod
    def setUpClass(cls):
        class Site(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def do_GET(self):
                text = cls.FILES.get(self.path.split("?")[0])
                ours = self.headers.get("Referer") == "https://player.example/" and self.headers.get("User-Agent") == "Phone"
                self.send_response(200 if text and ours else 403 if text else 404)
                self.send_header("Content-Type", "application/vnd.apple.mpegurl")
                self.end_headers()
                if text and ours:
                    self.wfile.write(text.encode())

        cls.server = ThreadingHTTPServer(("127.0.0.1", 0), Site)
        threading.Thread(target=cls.server.serve_forever, daemon=True).start()

    @classmethod
    def tearDownClass(cls):
        cls.server.shutdown()
        cls.server.server_close()

    def played(self, *names, referer="https://player.example/"):
        seen = [{"url": f"http://127.0.0.1:{self.server.server_port}/{n}", "referer": referer} for n in names]
        return json.loads(lookup.look_up_played(json.dumps(seen), "https://www.show.example/14", " Show \n 14 ", "Phone"))

    def test_the_list_of_all_qualities_wins(self):
        got = self.played("ad.m3u8", "long.m3u8", "all.m3u8")
        self.assertEqual([o["label"] for o in got["options"]], ["720p", "360p"])
        self.assertEqual((got["name"], got["site"], got["source"], got["length"]),
                         ("Show 14", "show.example", "https://www.show.example/14", 450))
        headers = got["options"][0]["parts"][0]["headers"]
        self.assertEqual((headers["Referer"], headers["User-Agent"]), ("https://player.example/", "Phone"))

    def test_the_longest_wins_over_an_ad(self):
        self.assertEqual(self.played("ad.m3u8", "gone.m3u8", "long.m3u8")["length"], 450)

    def test_nothing_to_use(self):
        self.assertEqual(self.played()["error"], lookup.NOT_PLAYED)
        self.assertEqual(self.played("all.m3u8", referer="https://other.example/")["error"], lookup.NOT_PLAYED)

    def test_copy_protected(self):
        self.assertIn("copy-protected", self.played("drm.m3u8")["error"])


if __name__ == "__main__":
    unittest.main()
