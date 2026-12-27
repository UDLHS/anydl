"""Run on the PC: python -m unittest discover mobile/android/tests

Needs the packages of app/requirements.txt that exist for the PC: yt-dlp and curl_cffi.
"""

import hashlib
import importlib.metadata
import io
import json
import os
import sys
import tempfile
import threading
import unittest
import zipfile

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "../app/src/main/python"))
import updates  # noqa: E402

BUILT_IN = updates._built_in()
PACKAGE = os.path.dirname(str(importlib.metadata.distribution("yt-dlp").locate_file("yt_dlp/__init__.py")))
_wheels = {}


def wheel(version, change=("", "")):
    """The installed yt-dlp with another version, and a change to one file."""
    if (version, change) not in _wheels:
        data = io.BytesIO()
        with zipfile.ZipFile(data, "w") as packed:
            for folder, _, names in os.walk(PACKAGE):
                for name in names:
                    if not name.endswith(".py"):
                        continue
                    path = os.path.join(folder, name)
                    inside = "yt_dlp/" + os.path.relpath(path, PACKAGE).replace(os.sep, "/")
                    with open(path, encoding="utf-8") as file:
                        text = file.read()
                    if inside == "yt_dlp/version.py":
                        text = f"__version__ = '{version}'\nRELEASE_GIT_HEAD = VARIANT = UPDATE_HINT = None\nCHANNEL = 'stable'\nORIGIN = 'yt-dlp/yt-dlp'\n_pkg_version = '{version}'\n"
                    if inside == change[0]:
                        text = change[1] + text
                    packed.writestr(inside, text)
            packed.writestr("../outside.py", "")
        _wheels[version, change] = data.getvalue()
    return _wheels[version, change]


class Updates(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = folder.name
        self.online = {}
        self.asked = []
        self.real_get = updates._get
        updates._get = self.get
        self.addCleanup(setattr, updates, "_get", self.real_get)
        self.restart()

    def restart(self):
        """As if the app was closed and opened."""
        updates._lookup, updates._version, updates._busy, updates._failed_check = None, "", 0, 0
        updates.start(self.folder)

    def publish(self, version, change=("", ""), **wrong):
        data = wheel(version, change)
        self.online[updates.RECENT] = f"<title>PyPI recent updates for yt-dlp</title><title>2099.01.01.232323.dev0</title><title>{version}</title><title>2020.01.01</title>".encode()
        file = {"filename": "yt_dlp-py3-none-any.whl", "yanked": False, "url": updates.FILES + "a.whl", "digests": {"sha256": hashlib.sha256(data).hexdigest()}}
        self.online[updates.ONE.format(version)] = json.dumps({"info": {"requires_python": wrong.pop("python", ">=3.11")}, "urls": [{**file, **wrong}]}).encode()
        self.online[updates.FILES + "a.whl"] = data

    def get(self, url, most):
        self.asked.append(url)
        if url not in self.online:
            raise OSError("no internet")
        return self.online[url]

    def running(self):
        updates.look_up("not a link")
        return sys.modules["yt_dlp.version"].__version__

    def left(self):
        return sorted(n for n in os.listdir(self.folder) if n != "state.json")

    def test_a_new_release_is_used_now_and_after_a_restart(self):
        self.assertEqual(self.running(), updates._import(None) and sys.modules["yt_dlp.version"].__version__)
        self.publish("2090.01.02")
        self.assertTrue(updates.check())
        self.assertEqual((updates.version(), self.running()), ("2090.01.02", "2090.01.02"))
        self.restart()
        self.assertEqual((updates.version(), self.running()), ("2090.01.02", "2090.01.02"))
        self.assertFalse(updates.check())
        self.publish("2090.02.01")
        self.assertTrue(updates.check())
        self.assertEqual(self.left(), ["2090.02.01"])
        self.assertFalse(os.path.exists(os.path.join(self.folder, "../outside.py")))

    def test_nothing_new_costs_one_small_request(self):
        self.publish(BUILT_IN)
        self.assertFalse(updates.check())
        self.assertEqual(self.asked, [updates.RECENT])

    def test_a_damaged_or_strange_download_changes_nothing(self):
        for wrong in ({"digests": {"sha256": "0" * 64}}, {"url": "https://example.com/a.whl"}):
            self.publish("2090.01.02", **wrong)
            with self.assertRaises(ValueError):
                updates.check()
            self.assertEqual((updates.version(), self.left()), (BUILT_IN, []))
        self.online.clear()
        with self.assertRaises(OSError):
            updates.check()
        self.assertIn("error", json.loads(updates.look_up("not a link", "", True)))

    def test_a_release_that_does_not_work_is_never_tried_again(self):
        breaks = {
            "yt_dlp/__init__.py": "raise RuntimeError('broken')\n",
            "yt_dlp/networking/_curlcffi.py": "raise ImportError('not this curl_cffi')\n",
            "yt_dlp/extractor/tiktok.py": "raise ImportError('moved')\n",
        }
        for i, change in enumerate(breaks.items()):
            version = f"2090.01.{i + 1:02}"
            self.publish(version, change)
            self.assertFalse(updates.check(), change)
            self.asked.clear()
            self.assertFalse(updates.check())
            self.assertEqual(self.asked, [updates.RECENT])
            self.assertNotEqual(self.running(), version)
            self.assertEqual((updates.version(), self.left()), (BUILT_IN, []))
        # The next one is welcome again.
        self.publish("2090.02.01")
        self.assertTrue(updates.check())

    def test_a_broken_release_keeps_the_one_before(self):
        self.publish("2090.01.01")
        updates.check()
        self.publish("2090.01.02", ("yt_dlp/__init__.py", "raise RuntimeError('broken')\n"))
        self.assertFalse(updates.check())
        self.assertEqual((updates.version(), self.running(), self.left()), ("2090.01.01", "2090.01.01", ["2090.01.01"]))

    def test_a_release_that_takes_the_app_down_is_dropped(self):
        self.publish("2090.01.02")
        updates._fetch("2090.01.02")
        updates._keep({"bad": [], "trying": {"2090.01.02": 2}})
        self.restart()
        self.running()
        self.assertEqual((updates.version(), self.left()), (BUILT_IN, []))

    def test_a_release_for_a_newer_python_is_skipped(self):
        self.publish("2090.01.02", python=">=3.99")
        self.assertFalse(updates.check())
        self.assertNotIn(updates.FILES + "a.whl", self.asked)

    def test_a_running_lookup_keeps_its_version(self):
        self.running()
        began, go_on = threading.Event(), threading.Event()
        old = updates._lookup
        old.look_up = lambda *_: (began.set(), go_on.wait(60)) and "{}"
        first = threading.Thread(target=updates.look_up, args=("a",))
        first.start()
        began.wait()
        self.publish("2090.01.02")
        self.assertTrue(updates.check())
        self.assertIs(updates._lookup, old)
        go_on.set()
        first.join()
        self.assertEqual(self.running(), "2090.01.02")

    def test_a_changed_site_gets_an_update_and_another_try(self):
        self.running()
        calls = []
        updates._lookup.look_up = lambda *_: calls.append(1) or json.dumps({"error": "x", "outdated": True})
        self.publish("2090.01.02")
        # Not on mobile data when the user wants Wi-Fi only.
        updates.look_up("http://127.0.0.1:1/", "", False)
        self.assertEqual(self.asked, [])
        answer = json.loads(updates.look_up("http://127.0.0.1:1/", "", True))
        self.assertEqual((updates.version(), len(calls)), ("2090.01.02", 2))
        self.assertFalse(answer["outdated"])

    def test_broken_notes_are_ignored(self):
        for text in ("", "[]", '{"bad": 1}'):
            with open(os.path.join(self.folder, "state.json"), "w") as file:
                file.write(text)
            self.assertEqual(updates.version(), BUILT_IN)


if __name__ == "__main__":
    unittest.main()
