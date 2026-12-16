# Renders the installer's two images from the app icon's SVG (needs ImageMagick: magick), in the app's Tokyo Night colours:
#   packaging/windows/dialog.png  986x624  (left panel of the install and exit pages)
#   packaging/windows/banner.png  986x116  (top strip of the progress and error pages)
# The installer shows PNG here (Windows Installer reads any WIC format, PNG included, from Windows 8 on:
# https://learn.microsoft.com/windows/win32/msi/bitmap-control) and stretches the picture to the page, which
# is 493x312 px at 100% display scale. The pictures are drawn at 2x that, so 150% and 200% scales are not
# upscaled (upscaling is what makes a picture look blocky). The MSI embeds the .png files, so run this and
# commit them whenever the icon or colours change.
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\installer-art.ps1
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$root = Split-Path $PSScriptRoot -Parent
$svgPath = Join-Path $root 'crates\tavo-gui\assets\icon.svg'
$out = Join-Path $root 'packaging\windows'
$S = 2   # pixels per 100%-scale pixel
function Rgb([string]$hex, [int]$alpha = 255) { $c = [System.Drawing.ColorTranslator]::FromHtml($hex); [System.Drawing.Color]::FromArgb($alpha, $c.R, $c.G, $c.B) }
$top = Rgb '#20233a'; $bottom = Rgb '#12131b'; $accent = Rgb '#7aa2f7'; $text = Rgb '#c0caf5'

# The glyph alone (the SVG's dark rounded tile removed), rendered by ImageMagick at 16x the pixels and scaled
# down for smooth edges, straight from the vector.
$glyphSvg = Join-Path ([IO.Path]::GetTempPath()) "tavo-glyph-$PID.svg"
(Get-Content $svgPath -Raw) -replace '<rect [^>]*/>', '' | Set-Content $glyphSvg -Encoding UTF8
function Render-Glyph([int]$size) {
    $png = Join-Path ([IO.Path]::GetTempPath()) "tavo-art-$PID-$size.png"
    & magick -background none -density 4096 $glyphSvg -resize ("{0}x{0}" -f $size) "PNG32:$png"
    if ($LASTEXITCODE) { throw 'magick failed' }
    $bytes = [IO.File]::ReadAllBytes($png)
    Remove-Item $png
    [System.Drawing.Image]::FromStream((New-Object IO.MemoryStream (,$bytes)))
}
function New-Canvas([int]$w, [int]$h) {
    $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'; $g.InterpolationMode = 'HighQualityBicubic'; $g.TextRenderingHint = 'AntiAlias'
    $g.Clear([System.Drawing.Color]::White)
    [pscustomobject]@{ Bmp = $bmp; G = $g }
}
# A soft round glow of the accent colour, brightest in the middle.
function Draw-Glow($g, [single]$cx, [single]$cy, [single]$r, [int]$alpha) {
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $path.AddEllipse($cx - $r, $cy - $r, 2 * $r, 2 * $r)
    $brush = New-Object System.Drawing.Drawing2D.PathGradientBrush $path
    $brush.CenterColor = Rgb '#7aa2f7' $alpha
    $brush.SurroundColors = @((Rgb '#7aa2f7' 0))
    $g.FillPath($brush, $path)
}
# Lossless PNG with the best compression and no metadata.
function Save-Image($bmp, [string]$name) {
    $tmp = Join-Path ([IO.Path]::GetTempPath()) "tavo-art-$PID-$name"
    $bmp.Save($tmp, [System.Drawing.Imaging.ImageFormat]::Png)
    & magick $tmp -strip -define png:compression-level=9 -define png:compression-strategy=1 "PNG24:$(Join-Path $out $name)"
    if ($LASTEXITCODE) { throw 'magick failed' }
    Remove-Item $tmp
}

# Dialog image: a 164 px wide dark panel (gradient, glow, glyph, name), the rest white for the page's text.
$c = New-Canvas (493 * $S) (312 * $S)
$g = $c.G
$panel = New-Object System.Drawing.Rectangle(0, 0, (164 * $S), (312 * $S))
$g.FillRectangle((New-Object System.Drawing.Drawing2D.LinearGradientBrush($panel, $top, $bottom, 90)), $panel)
$g.SetClip($panel)   # the glow must not tint the white half
Draw-Glow $g (82 * $S) (122 * $S) (96 * $S) 70
$g.ResetClip()
$glyph = Render-Glyph (128 * $S)
$g.DrawImage($glyph, (18 * $S), (58 * $S), (128 * $S), (128 * $S))
$font = New-Object System.Drawing.Font('Segoe UI Semibold', (28 * $S), [System.Drawing.FontStyle]::Regular, [System.Drawing.GraphicsUnit]::Pixel)
$fmt = New-Object System.Drawing.StringFormat
$fmt.Alignment = 'Center'
$g.DrawString('Tavo', $font, (New-Object System.Drawing.SolidBrush $text), (New-Object System.Drawing.RectangleF(0, (196 * $S), (164 * $S), (44 * $S))), $fmt)
# The panel's right edge: an accent line that fades out at the top and bottom.
$edge = New-Object System.Drawing.Rectangle((162 * $S), 0, (2 * $S), (312 * $S))
$fade = New-Object System.Drawing.Drawing2D.LinearGradientBrush($edge, (Rgb '#7aa2f7' 0), (Rgb '#7aa2f7' 0), 90)
$blend = New-Object System.Drawing.Drawing2D.ColorBlend 3
$blend.Colors = @((Rgb '#7aa2f7' 0), (Rgb '#7aa2f7' 230), (Rgb '#7aa2f7' 0))
$blend.Positions = @(0.0, 0.5, 1.0)
$fade.InterpolationColors = $blend
$g.FillRectangle($fade, $edge)
Save-Image $c.Bmp 'dialog.png'

# Banner: white, with a dark square at the right holding the glyph.
$c = New-Canvas (493 * $S) (58 * $S)
$g = $c.G
$tile = New-Object System.Drawing.Rectangle((435 * $S), 0, (58 * $S), (58 * $S))
$g.FillRectangle((New-Object System.Drawing.Drawing2D.LinearGradientBrush($tile, $top, $bottom, 90)), $tile)
$g.SetClip($tile)
Draw-Glow $g (464 * $S) (29 * $S) (26 * $S) 60
$g.ResetClip()
$small = Render-Glyph (44 * $S)
$g.DrawImage($small, (442 * $S), (7 * $S), (44 * $S), (44 * $S))
Save-Image $c.Bmp 'banner.png'
Remove-Item $glyphSvg
Write-Host "Wrote dialog.png and banner.png in $out"
