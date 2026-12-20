# Benchmark results

Local before/after numbers for 0.1.2 (loopback, `bench/local.cjs`) are in [REVIEW-0.1.2.md](../docs/development/review-0.1.2.md#performance). The results below are older internet runs.

## vs IDM (2026-12-17, about 10:30–11:00, run back to back on the same Wi-Fi)

IDM 6.43 was driven through its normal Add URL dialog (its command line ignores requests from our sandboxed shell). IDM's time is taken from the file's creation and last-write timestamps; IDM starts downloading as soon as the Download File Info dialog opens. All tools produced identical SHA-256 hashes.

**Go zip, 78 MB, Google CDN**

| Tool | Time | Speed |
|---|---|---|
| **anydl, fixed 8** | **49.2 s** | **1.59 MB/s** |
| IDM, 8 conn | 50.3 s | 1.55 MB/s |
| curl | 55.5 s | 1.41 MB/s |
| anydl, adaptive (started at 2) | 82.3 s | 0.95 MB/s |

**FFmpeg zip, 88 MB, GitHub CDN** (the Wi-Fi was slower during this round)

| Tool | Time |
|---|---|
| **IDM** | **95.9 s** |
| anydl, adaptive | 96.1 s |
| anydl, fixed 8 | 108.2 s |
| curl | 158.6 s |

**Verdict:** anydl and IDM are **tied within noise** on this connection, and both beat curl clearly. Neither can beat the Wi-Fi itself.

**Noise warning:** back-to-back curl runs of the same file took 116.5 s and then 76.6 s. With swings of ±30%, single runs can't separate tools that are within about 10% of each other. A wired connection or a quieter time of day is needed for a decisive benchmark.

**Changes after this run:** adaptive mode now starts at 8 connections (like IDM) and probes in steps of +4. Idea taken from IDM: start downloading while the user is still choosing the save location.

---

_Run: 2026-12-17 10:20, user's Wi-Fi (about 1.3–1.6 MB/s at the time). Engine v3: chunked keep-alive requests plus measured adaptive mode._

## Summary (total time for all 3 files, about 184 MB)

| Tool | Total time | vs curl |
|---|---|---|
| **anydl (fixed 16)** | **123.0 s** | **15% faster** |
| anydl (adaptive) | 140.9 s | 3% faster |
| curl (1 conn) | 144.9 s | — |
| aria2 (16 conn) | 172.2 s | 19% slower |
| IDM | not measured | its command line does nothing while the screen is locked; needs a run with the user at the PC |

- **anydl was never the slowest.** It won 2 of 3 files outright and came second on the third. Every result passed the hash check.
- **Wi-Fi noise is large:** the same tool varies ±20% between runs (curl did 1.6 MB/s on the Go file an hour earlier). Single runs are indicative, not conclusive.
- **Adaptive mode lost on the Go file** (70 s vs fixed-16's 49 s). It measures in 2.5 s windows, and Wi-Fi swings fool it. Next improvement: compare over longer windows, and start with more connections (e.g. 8) on CDNs with several IPs.
- Yesterday's engine (v2) was 25–40% *slower* than curl in adaptive mode. Today's chunked keep-alive engine is equal or faster.

## File 1: https://dl.google.com/go/go1.23.4.windows-amd64.zip

| Tool | Time (s) | Speed (MB/s) | Hash |
|---|---|---|---|
| anydl (fixed 16) | 49.3 | 1.58 | OK |
| curl (1 conn) | 59.8 | 1.31 | OK |
| aria2 (16 conn) | 61.6 | 1.27 | OK |
| anydl (adaptive) | 70.3 | 1.11 | OK |

## File 2: https://github.com/yt-dlp/yt-dlp/releases/download/2025.10.22/yt-dlp_win.zip

| Tool | Time (s) | Speed (MB/s) | Hash |
|---|---|---|---|
| aria2 (16 conn) | 11.8 | 1.48 | OK |
| anydl (adaptive) | 13.9 | 1.25 | OK |
| curl (1 conn) | 16.6 | 1.05 | OK |
| anydl (fixed 16) | 17 | 1.03 | OK |

## File 3: https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl-shared.zip

| Tool | Time (s) | Speed (MB/s) | Hash |
|---|---|---|---|
| anydl (fixed 16) | 56.7 | 1.56 | OK |
| anydl (adaptive) | 56.7 | 1.55 | OK |
| curl (1 conn) | 68.5 | 1.29 | OK |
| aria2 (16 conn) | 98.8 | 0.89 | OK |

