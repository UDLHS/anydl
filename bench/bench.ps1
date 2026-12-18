# Benchmark anydl against curl, aria2 and IDM on the same files, same network.
# Tools run one after another per file (interleaved) so Wi-Fi changes hit all
# tools roughly equally. Every result is hash-checked.
param(
    [ValidateRange(1,100)][int]$Rounds = 1,
    [string]$Aria2 = "",
    [string]$AnyDl = "$PSScriptRoot\..\engine\target\release\anydl.exe",
    [string]$Out = "$env:TEMP\anydl-bench",
    [string]$Results = "$PSScriptRoot\run-$(Get-Date -Format yyyyMMdd-HHmmss).md",
    [switch]$SkipIdm,
    [string[]]$Urls = @(
        "https://dl.google.com/go/go1.23.4.windows-amd64.zip",
        "https://github.com/yt-dlp/yt-dlp/releases/download/2025.10.22/yt-dlp_win.zip",
        "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl-shared.zip"
    )
)

$ErrorActionPreference = 'Stop'
function Get-BenchmarkDigest([string]$Path) {
    $stream = [IO.File]::OpenRead($Path)
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $hex = [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '')
        if ($hex -notmatch '^[0-9A-F]{64}$') { throw 'Invalid SHA-256 result' }
        return $hex
    } finally {
        $stream.Dispose()
        $sha.Dispose()
    }
}

if (!(Test-Path -LiteralPath $AnyDl -PathType Leaf)) { throw "Build the anydl CLI first." }
$idm = "C:\Program Files (x86)\Internet Download Manager\IDMan.exe"

$tools = [ordered]@{
    "curl (1 conn)"     = { param($u, $d, $n) & curl.exe -sL --fail -o (Join-Path $d $n) $u }
    "anydl (adaptive)"  = { param($u, $d, $n) & $anydl -o $d --name $n $u | Out-Null }
    "anydl (fixed 16)"  = { param($u, $d, $n) & $anydl --fixed -n 16 -o $d --name $n $u | Out-Null }
}
if ($Aria2 -and (Test-Path $Aria2)) {
    $tools["aria2 (16 conn)"] = { param($u, $d, $n) & $Aria2 -x16 -s16 -k1M --file-allocation=none --console-log-level=error --summary-interval=0 -q -d $d -o $n $u }
}
if (-not $SkipIdm -and (Test-Path $idm)) {
    $tools["IDM (its settings)"] = {
        param($u, $d, $n)
        & $idm /d $u /p $d /f $n /n
        $f = Join-Path $d $n
        $deadline = (Get-Date).AddMinutes(20)
        # IDM assembles the file at the very end, so wait for the final file
        # to exist and stop changing.
        while ((Get-Date) -lt $deadline) {
            Start-Sleep -Milliseconds 250
            if (Test-Path $f) {
                $a = (Get-Item $f).Length; Start-Sleep -Milliseconds 500
                if ((Get-Item $f).Length -eq $a -and $a -gt 0) { break }
            }
        }
    }
}

# Never delete or reuse a caller-supplied folder.
$Out = Join-Path $Out ([guid]::NewGuid().ToString("N"))
if (Test-Path -LiteralPath $Results) { throw "Choose a new report filename. Existing report preserved." }
New-Item -ItemType Directory -Force $Out | Out-Null

$rows = @()
$i = 0
foreach ($u in $Urls) {
    $i++
    $name = "file$i" + [IO.Path]::GetExtension(([uri]$u).AbsolutePath)
    $refHash = $null
    for ($round=1; $round -le $Rounds; $round++) {
        $order = @($tools.Keys | Get-Random -Count $tools.Count)
        foreach ($t in $order) {
            $d = Join-Path $Out ("{0}-{1}-{2}" -f $i, $round, ($t -replace '[^a-zA-Z0-9]', ''))
            New-Item -ItemType Directory -Force $d | Out-Null
            Write-Host "[$i] round $round of $Rounds - $t"
            $sw = [Diagnostics.Stopwatch]::StartNew()
            $failed = $false
            try {
                & $tools[$t] $u $d $name
                if ($t -notlike "IDM*" -and $LASTEXITCODE -ne 0) { $failed = $true }
            } catch { $failed = $true }
            $sw.Stop()
            $f = Join-Path $d $name
            if (!$failed -and (Test-Path -LiteralPath $f -PathType Leaf) -and (Get-Item -LiteralPath $f).Length -gt 0) {
                $size = (Get-Item $f).Length
                $hash = Get-BenchmarkDigest $f
                if (-not $refHash) { $refHash = $hash }
                $ok = if ($hash -eq $refHash) { "OK" } else { "MISMATCH" }
                $mbps = $size / 1MB / $sw.Elapsed.TotalSeconds
                $rows += [pscustomobject]@{ File = $i; Round = $round; Url = ([uri]$u).GetLeftPart([UriPartial]::Path); Tool = $t; Seconds = [math]::Round($sw.Elapsed.TotalSeconds, 4); MBps = [math]::Round($mbps, 2); Hash = $ok; Digest = $hash }
                Write-Host ("  {0:N1}s  {1:N2} MiB/s  {2}" -f $sw.Elapsed.TotalSeconds, $mbps, $ok)
                Remove-Item -LiteralPath $f -Force
            } else {
                $rows += [pscustomobject]@{ File = $i; Round = $round; Url = ([uri]$u).GetLeftPart([UriPartial]::Path); Tool = $t; Seconds = "-"; MBps = "-"; Hash = "FAILED" }
                Write-Host "  FAILED"
            }
        }
    }
}
$md = @("# Benchmark results", "", "_Run: $(Get-Date -Format 'yyyy-MM-dd HH:mm')_", "")
foreach ($g in ($rows | Group-Object File)) {
    $reference = $g.Group | Where-Object Hash -eq "OK" | Select-Object -First 1 -ExpandProperty Digest
    $md += "## File $($g.Name): $($g.Group[0].Url)", "", "Reference SHA-256 $reference", "", "| Round | Tool | Time (s) | Speed (MiB/s) | Hash |", "|---|---|---|---|---|"
    foreach ($r in ($g.Group | Sort-Object { if ($_.Seconds -is [string]) { 1e9 } else { $_.Seconds } })) {
        $md += "| $($r.Round) | $($r.Tool) | $($r.Seconds) | $($r.MBps) | $($r.Hash) |"
    }
    $md += "", "| Tool | Successful trials | Median (s) |", "|---|---|---|"
    foreach ($tool in ($g.Group | Group-Object Tool)) {
        $times = @($tool.Group | Where-Object Hash -eq "OK" | Sort-Object Seconds | Select-Object -ExpandProperty Seconds)
        $n = $times.Count
        $median = if ($n) { ($times[[math]::Floor(($n - 1) / 2)] + $times[[math]::Floor($n / 2)]) / 2 } else { "-" }
        $md += "| $($tool.Name) | $n / $Rounds | $median |"
    }
    $md += ""
}
$md | Set-Content -Encoding utf8 $Results
Write-Host "Results written to $Results"
