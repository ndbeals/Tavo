# Rebuilds crates\tavo-gui\windows\app-icon.ico from assets\icon.svg (needs ImageMagick: magick).
# The frames are rendered from the SVG at 4x and scaled down (smooth edges). PNG is lossless; -strip drops
# metadata and compression level 9 is the smallest zlib setting.
# The 256 and 128 px frames are PNG-compressed (about 5 KB each; as BMP they were 270 and 68 KB, and
# every exe that embeds the icon paid for them). The small frames stay BMP, which every Windows
# version reads. Windows reads PNG frames from Vista on.
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\build-icon.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$svg = Join-Path $root 'crates\tavo-gui\assets\icon.svg'
$ico = Join-Path $root 'crates\tavo-gui\windows\app-icon.ico'
$tmp = Join-Path ([IO.Path]::GetTempPath()) "tavo-icon-$PID"
New-Item -ItemType Directory $tmp | Out-Null
try {
    $small = Join-Path $tmp 'small.ico'
    & magick -background none -density 384 $svg -define icon:auto-resize=64,48,32,24,16 $small
    if ($LASTEXITCODE) { throw 'magick failed (small frames)' }
    $frames = [System.Collections.Generic.List[object]]::new()
    foreach ($size in 256, 128) {
        $png = Join-Path $tmp "$size.png"
        & magick -background none -density 1536 $svg -resize ("{0}x{0}" -f $size) -strip -define png:compression-level=9 -define png:compression-strategy=1 "PNG32:$png"
        if ($LASTEXITCODE) { throw "magick failed ($size px)" }
        $frames.Add([pscustomobject]@{ Size = $size; Bytes = [IO.File]::ReadAllBytes($png) })
    }
    # Copy the small BMP frames out of the ICO magick wrote (header 6 bytes, then 16-byte entries).
    $b = [IO.File]::ReadAllBytes($small)
    $count = [BitConverter]::ToUInt16($b, 4)
    for ($i = 0; $i -lt $count; $i++) {
        $e = 6 + 16 * $i
        $len = [BitConverter]::ToUInt32($b, $e + 8)
        $off = [BitConverter]::ToUInt32($b, $e + 12)
        $size = if ($b[$e] -eq 0) { 256 } else { [int]$b[$e] }
        $frames.Add([pscustomobject]@{ Size = $size; Bytes = $b[$off..($off + $len - 1)] })
    }
    $ms = New-Object IO.MemoryStream
    $w = New-Object IO.BinaryWriter $ms
    $w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$frames.Count)
    $offset = 6 + 16 * $frames.Count
    foreach ($f in $frames) {
        $dim = if ($f.Size -ge 256) { 0 } else { $f.Size }
        $w.Write([byte]$dim); $w.Write([byte]$dim); $w.Write([byte]0); $w.Write([byte]0)
        $w.Write([uint16]1); $w.Write([uint16]32)
        $w.Write([uint32]$f.Bytes.Length); $w.Write([uint32]$offset)
        $offset += $f.Bytes.Length
    }
    foreach ($f in $frames) { $w.Write([byte[]]$f.Bytes) }
    $w.Flush()
    [IO.File]::WriteAllBytes($ico, $ms.ToArray())
    Write-Host ("Wrote {0} ({1} bytes, {2} frames)" -f $ico, $ms.Length, $frames.Count)
}
finally { Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue }
