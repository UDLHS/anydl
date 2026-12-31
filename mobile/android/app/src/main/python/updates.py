"""Keeps yt-dlp up to date, because sites change more often than anydl.

New releases come from PyPI, where the built-in one comes from too. Each is
checked against PyPI's SHA-256 and tried out before it is used. If it doesn't
work, the one before it stays.
"""

import hashlib
import importlib
import importlib.metadata
import importlib.util
import io
import json
import os
import re
import shutil
import sys
import threading
import time
import urllib.request
import zipfile

# A few kB; the full list is a hundred times bigger.
RECENT = "https://pypi.org/rss/project/yt-dlp/releases.xml"
ALL = "https://pypi.org/pypi/yt-dlp/json"
ONE = "https://pypi.org/pypi/yt-dlp/{}/json"
FILES = "https://files.pythonhosted.org/"
BIGGEST = 30_000_000
# Test releases have ".dev0" at the end.
RELEASE = re.compile(r"\d{4}\.\d{1,2}\.\d{1,2}(\.\d+)?")

_folder = ""
# One download at a time, and one change of version at a time.
_fetching = threading.Lock()
_changing = threading.Lock()
_lookup = None
_version = ""
_busy = 0
_failed_check = 0.0


def start(folder):
    """`folder`: only for this. Must be called first."""
    global _folder
    _folder = os.path.abspath(folder)
    os.makedirs(folder, exist_ok=True)


def version():
    """The one in use, or the one that would be used."""
    return _version or _candidates()[0]


def look_up(url, cookies="", may_update=False, item=None):
    """lookup.look_up(), once more with a newer yt-dlp if the site has changed."""
    global _failed_check
    answer = _run("look_up", url, cookies, item)
    # Many failures in a row shouldn't ask PyPI every time.
    if may_update and json.loads(answer).get("outdated") and time.time() - _failed_check > 600:
        _failed_check = time.time()
        try:
            newer = check()
        except Exception:
            return answer
        if newer:
            return _run("look_up", url, cookies, item)
    return answer


def look_up_played(seen, page, title, agent, cookies):
    """lookup.look_up_played()"""
    return _run("look_up_played", seen, page, title, agent, cookies)


def check():
    """Gets the newest release if there is one. True if it is now in use, or soon."""
    with _fetching:
        newest = _newest()
        if _key(newest) <= _key(_candidates()[0]) or newest in _state()["bad"]:
            return False
        _fetch(newest)
        with _changing:
            # Otherwise the next lookup takes it.
            if not _busy:
                _load()
        return newest not in _state()["bad"]


def _run(what, *values):
    global _busy
    with _changing:
        # Never under a lookup that is still running.
        if _lookup is None or (not _busy and _candidates()[0] != _version):
            _load()
        module = _lookup
        _busy += 1
    try:
        return getattr(module, what)(*values)
    finally:
        with _changing:
            _busy -= 1


def _key(name):
    return tuple(int(n) for n in name.split("."))


def _built_in():
    return ".".join(str(n) for n in _key(importlib.metadata.version("yt-dlp")))


def _candidates():
    """Usable versions, newest first. The built-in one is always there, and last."""
    built_in = _built_in()
    bad = _state()["bad"]
    got = [n for n in os.listdir(_folder) if RELEASE.fullmatch(n) and n not in bad and _key(n) > _key(built_in)]
    return sorted(got, key=_key, reverse=True) + [built_in]


def _load():
    """Imports the best version that works."""
    global _lookup, _version
    choices = _candidates()
    for name in choices[:-1]:
        state = _state()
        # It took the whole app down, twice.
        if state["trying"].get(name, 0) >= 2:
            _refuse(name)
            continue
        state["trying"][name] = state["trying"].get(name, 0) + 1
        _keep(state)
        try:
            _lookup = _import(os.path.join(_folder, name))
            _version = name
        except Exception:
            _refuse(name)
            continue
        state = _state()
        state["trying"].pop(name, None)
        _keep(state)
        _tidy(name)
        return
    _lookup = _import(None)
    _version = choices[-1]
    _tidy(None)


def _import(path):
    for name in list(sys.modules):
        if name == "lookup" or name.split(".")[0] in ("yt_dlp", "yt_dlp_plugins"):
            del sys.modules[name]
    sys.meta_path[:] = [f for f in sys.meta_path if not type(f).__module__.startswith("yt_dlp")]
    sys.path[:] = [p for p in sys.path if not (isinstance(p, str) and p.startswith(_folder))]
    if path:
        sys.path.insert(0, path)
    importlib.invalidate_caches()
    module = importlib.import_module("lookup")
    # There is nothing to fall back to from the built-in one.
    if path:
        module.try_out()
        if not sys.modules["yt_dlp"].__file__.startswith(path):
            raise ImportError("the built-in yt-dlp was used instead")
    return module


def _refuse(name):
    state = _state()
    state["trying"].pop(name, None)
    state["bad"] = [*state["bad"], name][-20:]
    _keep(state)


def _tidy(used):
    """Leaves only the version in use."""
    for name in os.listdir(_folder):
        if name != used and name != "state.json" and not name.endswith(".new"):
            shutil.rmtree(os.path.join(_folder, name), ignore_errors=True)


def _state():
    try:
        with open(os.path.join(_folder, "state.json"), encoding="utf-8") as file:
            state = json.load(file)
        return {"bad": list(state["bad"]), "trying": dict(state["trying"])}
    except (OSError, ValueError, KeyError, TypeError):
        return {"bad": [], "trying": {}}


def _keep(state):
    path = os.path.join(_folder, "state.json")
    with open(path + ".new", "w", encoding="utf-8") as file:
        json.dump(state, file)
    os.replace(path + ".new", path)


def _get(url, most):
    request = urllib.request.Request(url, headers={"User-Agent": "anydl"})
    with urllib.request.urlopen(request, timeout=20) as answer:
        data = answer.read(most + 1)
    if len(data) > most:
        raise ValueError(f"{url} is too big")
    return data


def _newest():
    names = re.findall(r"<title>([^<]+)</title>", _get(RECENT, 1_000_000).decode())
    names = [n for n in names if RELEASE.fullmatch(n)]
    # Test releases may have pushed the real ones out.
    return max(names, key=_key) if names else json.loads(_get(ALL, BIGGEST))["info"]["version"]


def _fetch(name):
    if not RELEASE.fullmatch(name):
        raise ValueError(f"unexpected version {name}")
    about = json.loads(_get(ONE.format(name), BIGGEST))
    wheel = next(f for f in about["urls"] if f["filename"].endswith("-py3-none-any.whl") and not f["yanked"])
    needs = re.search(r">=\s*3\.(\d+)", about["info"].get("requires_python") or "")
    if needs and int(needs[1]) > sys.version_info[1]:
        _refuse(name)
        return
    if not wheel["url"].startswith(FILES):
        raise ValueError(f"unexpected address {wheel['url']}")
    data = _get(wheel["url"], BIGGEST)
    if hashlib.sha256(data).hexdigest() != wheel["digests"]["sha256"]:
        raise ValueError("the download is damaged")
    # Only complete ones get their real name.
    target = os.path.join(_folder, name)
    fresh = target + ".new"
    shutil.rmtree(fresh, ignore_errors=True)
    with zipfile.ZipFile(io.BytesIO(data)) as packed:
        packed.extractall(fresh, [n for n in packed.namelist() if n.startswith("yt_dlp/")])
    shutil.rmtree(target, ignore_errors=True)
    os.rename(fresh, target)
