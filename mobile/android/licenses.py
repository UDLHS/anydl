"""Writes licenses/index.html: everything inside the app that isn't a Rust library.

Run it after changing requirements.txt or the libraries in app/build.gradle.kts:
  python mobile/android/licenses.py
The Rust libraries are in rust.html; see about.toml.
"""

import html
import pathlib
import urllib.request

GITHUB = "https://raw.githubusercontent.com/"
APACHE = "https://www.apache.org/licenses/LICENSE-2.0.txt"
# Name, home page, licence, its text.
PARTS = [
    ("Python 3.13", "https://www.python.org", "PSF-2.0", GITHUB + "python/cpython/v3.13.0/LICENSE"),
    ("Chaquopy", "https://chaquo.com/chaquopy", "MIT", GITHUB + "chaquo/chaquopy/master/LICENSE.txt"),
    ("OpenSSL", "https://www.openssl.org", "Apache-2.0", APACHE),
    ("SQLite", "https://www.sqlite.org", "Public domain", None),
    ("bzip2", "https://sourceware.org/bzip2", "bzip2-1.0.6", GITHUB + "libarchive/bzip2/master/COPYING"),
    ("XZ Utils (liblzma)", "https://tukaani.org/xz", "0BSD, before that public domain", GITHUB + "tukaani-project/xz/master/COPYING.0BSD"),
    ("yt-dlp", "https://github.com/yt-dlp/yt-dlp", "Unlicense", GITHUB + "yt-dlp/yt-dlp/2026.12.12/LICENSE"),
    ("yt-dlp-ejs", "https://github.com/yt-dlp/ejs", "Unlicense", GITHUB + "yt-dlp/ejs/0.9.0/LICENSE"),
    ("certifi", "https://github.com/certifi/python-certifi", "MPL-2.0", GITHUB + "certifi/python-certifi/master/LICENSE"),
    ("curl_cffi", "https://github.com/lexiforest/curl_cffi", "MIT", GITHUB + "lexiforest/curl_cffi/v0.16.1/LICENSE"),
    ("curl-impersonate", "https://github.com/lexiforest/curl-impersonate", "MIT", GITHUB + "lexiforest/curl-impersonate/main/LICENSE"),
    ("curl", "https://curl.se", "curl", GITHUB + "curl/curl/master/COPYING"),
    ("BoringSSL", "https://boringssl.googlesource.com/boringssl", "Apache-2.0 and others", GITHUB + "google/boringssl/main/LICENSE"),
    ("nghttp2", "https://nghttp2.org", "MIT", GITHUB + "nghttp2/nghttp2/master/COPYING"),
    ("nghttp3", "https://github.com/ngtcp2/nghttp3", "MIT", GITHUB + "ngtcp2/nghttp3/main/COPYING"),
    ("ngtcp2", "https://github.com/ngtcp2/ngtcp2", "MIT", GITHUB + "ngtcp2/ngtcp2/main/COPYING"),
    ("Brotli", "https://github.com/google/brotli", "MIT", GITHUB + "google/brotli/master/LICENSE"),
    ("Zstandard", "https://github.com/facebook/zstd", "BSD-3-Clause", GITHUB + "facebook/zstd/dev/LICENSE"),
    ("zlib", "https://zlib.net", "Zlib", GITHUB + "madler/zlib/master/LICENSE"),
    ("CFFI", "https://github.com/python-cffi/cffi", "MIT", GITHUB + "python-cffi/cffi/v1.17.1/LICENSE"),
    ("libffi", "https://github.com/libffi/libffi", "MIT", GITHUB + "libffi/libffi/master/LICENSE"),
    ("pycparser", "https://github.com/eliben/pycparser", "BSD-3-Clause", GITHUB + "eliben/pycparser/main/LICENSE"),
    ("AndroidX, Jetpack Compose and Media3", "https://developer.android.com/jetpack/androidx", "Apache-2.0", APACHE),
    ("Kotlin and its coroutines", "https://kotlinlang.org", "Apache-2.0", APACHE),
    ("Guava", "https://github.com/google/guava", "Apache-2.0", APACHE),
    ("rustls-platform-verifier for Android", "https://github.com/rustls/rustls-platform-verifier", "MIT or Apache-2.0", APACHE),
]


def text(link, known={}):
    if link not in known:
        with urllib.request.urlopen(link, timeout=30) as answer:
            known[link] = answer.read().decode("utf-8")
    return known[link]


def main():
    here = pathlib.Path(__file__).parent
    shown = {}
    rows = [("anydl", "https://github.com/UDLHS/anydl", "MIT", (here / "../../LICENSE").read_text("utf-8"))]
    rows += [(name, home, licence, text(link) if link else "") for name, home, licence, link in PARTS]
    out = [
        '<!DOCTYPE html>\n<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>Licences</title>',
        "<style>body{font:15px/1.5 system-ui,sans-serif;margin:24px auto;max-width:860px;padding:0 16px;color:#1c2430;background:#fff}"
        "pre{white-space:pre-wrap;background:#f4f6f9;padding:12px;font-size:12px}a{color:#0e5bb5}</style></head><body>",
        "<h1>Licences</h1><p>anydl is free and open source. It is built with the work of others, listed here. "
        "Everything is used unchanged; the names lead to the source code.</p>",
        '<p><a href="rust.html">The Rust libraries have their own list.</a></p>',
    ]
    for name, home, licence, words in rows:
        out.append(f'<h2><a href="{home}">{html.escape(name)}</a></h2><p>{html.escape(licence)}</p>')
        if words in shown:
            out.append(f"<p>The same text as for {html.escape(shown[words])}.</p>")
        elif words:
            shown[words] = name
            out.append(f"<pre>{html.escape(words.strip())}</pre>")
    out.append("</body></html>\n")
    (here / "licenses/index.html").write_text("\n".join(out), "utf-8", newline="\n")


if __name__ == "__main__":
    main()
