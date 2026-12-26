"""Which formats are offered. Run: python -m unittest discover mobile/android/tests"""

import json
import pathlib
import sys
import unittest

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


if __name__ == "__main__":
    unittest.main()
