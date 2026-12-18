# Times an IDM download started by hand: records when IDM's temp folder for
# the file appears (download started) and when the final file appears and
# stops growing (download + assembly finished).
param([string]$Dir, [string]$Name, [string]$Log)
$stem = [IO.Path]::GetFileNameWithoutExtension($Name)
$tmpRoot = Join-Path $env:APPDATA "IDM\DwnlData"
$before = @(Get-ChildItem $tmpRoot -Recurse -Directory -ErrorAction SilentlyContinue | ForEach-Object FullName)
$start = $null
$deadline = (Get-Date).AddMinutes(15)
while ((Get-Date) -lt $deadline) {
    if (-not $start) {
        $new = Get-ChildItem $tmpRoot -Recurse -Directory -ErrorAction SilentlyContinue | Where-Object { $before -notcontains $_.FullName }
        if ($new) { $start = Get-Date; "start $($start.ToString('o')) $($new[0].Name)" | Add-Content $Log }
    }
    $f = Join-Path $Dir $Name
    if (Test-Path $f) {
        $a = (Get-Item $f).Length; Start-Sleep -Milliseconds 300
        if ((Get-Item $f).Length -eq $a -and $a -gt 0) {
            $end = Get-Date
            if (-not $start) { $start = $end }
            "end $($end.ToString('o')) bytes=$a seconds=$([math]::Round(($end - $start).TotalSeconds,1)) sha256=$((Get-FileHash $f).Hash)" | Add-Content $Log
            break
        }
    }
    Start-Sleep -Milliseconds 100
}
