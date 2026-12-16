# Renders the installer's two images from the app icon's SVG (needs ImageMagick: magick), in the app's Tokyo Night colours:
#   packaging/windows/dialog.png  493x312  (left panel of the install and exit pages)
#   packaging/windows/banner.png  493x58   (top strip of the progress and error pages)
# The installer shows PNG here (Windows Installer reads any WIC format, PNG included, from Windows 8 on:
# https://learn.microsoft.com/windows/win32/msi/bitmap-control). The MSI embeds the .png files, so run this and commit them whenever the icon or colours change.
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\installer-art.ps1
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$root = Split-Path $PSScriptRoot -Parent
$svg = Join-Path $root 'crates\tavo-gui\assets\icon.svg'
$out = Join-Path $root 'packaging\windows'
$frame = [System.Drawing.ColorTranslator]::FromHtml('#161720')
$accent = [System.Drawing.ColorTranslator]::FromHtml('#7aa2f7')
$text = [System.Drawing.ColorTranslator]::FromHtml('#c0caf5')

function New-Canvas([int]$w, [int]$h) {
    $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'
    $g.InterpolationMode = 'HighQualityBicubic'
    $g.TextRenderingHint = 'AntiAliasGridFit'
    $g.Clear([System.Drawing.Color]::White)
    [pscustomobject]@{ Bmp = $bmp; G = $g }
}

# The mouse glyph, rendered by ImageMagick straight from the SVG at the size drawn (no resampling of a
# raster), at 16x the pixels and scaled down for smooth edges. Windows installer images must be BMP.
function Render-Icon([int]$size) {
    $png = Join-Path ([IO.Path]::GetTempPath()) "tavo-art-$PID-$size.png"
    & magick -background none -density 4096 $svg -resize ("{0}x{0}" -f $size) "PNG32:$png"
    if ($LASTEXITCODE) { throw 'magick failed' }
    $bytes = [IO.File]::ReadAllBytes($png)
    Remove-Item $png
    [System.Drawing.Image]::FromStream((New-Object IO.MemoryStream (,$bytes)))
}
# Lossless PNG with the best compression and no metadata (these are flat colours: a few KB each).
function Save-Image($bmp, [string]$name) {
    $tmp = Join-Path ([IO.Path]::GetTempPath()) "tavo-art-$PID-$name"
    $bmp.Save($tmp, [System.Drawing.Imaging.ImageFormat]::Png)
    & magick $tmp -strip -define png:compression-level=9 -define png:compression-strategy=1 "PNG24:$(Join-Path $out $name)"
    if ($LASTEXITCODE) { throw 'magick failed' }
    Remove-Item $tmp
}
$icon96 = Render-Icon 96
$icon46 = Render-Icon 46

# Dialog image: a dark panel 164 px wide, the rest white, where the page's text goes.
$c = New-Canvas 493 312
$c.G.FillRectangle((New-Object System.Drawing.SolidBrush $frame), 0, 0, 164, 312)
$c.G.FillRectangle((New-Object System.Drawing.SolidBrush $accent), 162, 0, 2, 312)
$c.G.DrawImage($icon96, 34, 74, 96, 96)
$font = New-Object System.Drawing.Font('Segoe UI Semibold', 22, [System.Drawing.FontStyle]::Regular, [System.Drawing.GraphicsUnit]::Pixel)
$fmt = New-Object System.Drawing.StringFormat
$fmt.Alignment = 'Center'
$c.G.DrawString('Tavo', $font, (New-Object System.Drawing.SolidBrush $text), (New-Object System.Drawing.RectangleF(0, 184, 162, 34)), $fmt)
Save-Image $c.Bmp 'dialog.png'

# Banner: white, with the icon at the right, over a dark square the height of the strip.
$c = New-Canvas 493 58
$c.G.FillRectangle((New-Object System.Drawing.SolidBrush $frame), 435, 0, 58, 58)
$c.G.DrawImage($icon46, 441, 6, 46, 46)
Save-Image $c.Bmp 'banner.png'
Write-Host "Wrote dialog.png and banner.png in $out"
