# Benchmark anydl against curl, aria2 and IDM on the same files, same network.
# Tools run one after another per file (interleaved) so Wi-Fi changes hit all
# tools roughly equally. Every result is hash-checked.
param(
    [string]$Aria2 = "",
    [string]$Out = "$env:TEMP\anydl-bench",
    [string]$Results = "$PSScriptRoot\results.md",
    [switch]$SkipIdm,
    [string[]]$Urls = @(
        "https://dl.google.com/go/go1.23.4.windows-amd64.zip",
        "https://github.com/yt-dlp/yt-dlp/releases/download/2025.10.22/yt-dlp_win.zip",
        "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl-shared.zip"
    )
)

$anydl = Join-Path $PSScriptRoot "..\engine\target\release\anydl.exe"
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

Remove-Item -Recurse -Force $Out -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $Out | Out-Null

$rows = @()
$i = 0
foreach ($u in $Urls) {
    $i++
    $name = "file$i" + [IO.Path]::GetExtension(([uri]$u).AbsolutePath)
    $refHash = $null
    foreach ($t in $tools.Keys) {
        $d = Join-Path $Out ("{0}-{1}" -f $i, ($t -replace '[^a-zA-Z0-9]', ''))
        New-Item -ItemType Directory -Force $d | Out-Null
        Write-Host "[$i] $t  $u"
        $sw = [Diagnostics.Stopwatch]::StartNew()
        try { & $tools[$t] $u $d $name } catch { Write-Host "  failed: $_" }
        $sw.Stop()
        $f = Join-Path $d $name
        if (Test-Path $f) {
            $size = (Get-Item $f).Length
            $hash = (Get-FileHash $f -Algorithm SHA256).Hash
            if (-not $refHash) { $refHash = $hash }
            $ok = if ($hash -eq $refHash) { "OK" } else { "MISMATCH" }
            $mbps = $size / 1MB / $sw.Elapsed.TotalSeconds
            $rows += [pscustomobject]@{ File = $i; Url = $u; Tool = $t; Seconds = [math]::Round($sw.Elapsed.TotalSeconds, 1); MBps = [math]::Round($mbps, 2); Hash = $ok }
            Write-Host ("  {0:N1}s  {1:N2} MB/s  {2}" -f $sw.Elapsed.TotalSeconds, $mbps, $ok)
            Remove-Item -Force $f
        } else {
            $rows += [pscustomobject]@{ File = $i; Url = $u; Tool = $t; Seconds = "-"; MBps = "-"; Hash = "FAILED" }
            Write-Host "  FAILED"
        }
    }
}

$md = @("# Benchmark results", "", "_Run: $(Get-Date -Format 'yyyy-MM-dd HH:mm')_", "")
foreach ($g in ($rows | Group-Object File)) {
    $md += "## File $($g.Name): $($g.Group[0].Url)", "", "| Tool | Time (s) | Speed (MB/s) | Hash |", "|---|---|---|---|"
    foreach ($r in ($g.Group | Sort-Object { if ($_.Seconds -is [string]) { 1e9 } else { $_.Seconds } })) {
        $md += "| $($r.Tool) | $($r.Seconds) | $($r.MBps) | $($r.Hash) |"
    }
    $md += ""
}
$md | Set-Content -Encoding utf8 $Results
Write-Host "Results written to $Results"
