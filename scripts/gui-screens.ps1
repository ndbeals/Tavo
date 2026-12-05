# Captures one dev screen of tavo-gui and writes a side-by-side page with the approved PNG:
#   mise run gui:screens -- <id>   ->  target/gui-screens/<id>.{png,html}
# The id -> approved PNG map is the table in docs/gui-screens.md; an id without one shows the
# capture alone. The window is always a fake build on instance dev.
param(
    [Parameter(Mandatory)][ValidatePattern('^[A-Za-z0-9-]+$')][string]$Id,
    # Only print the approved PNGs the table gives this id (no build, no window).
    [switch]$MapOnly
)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent

# Table rows are "| `id`, `id` | PNG names, or text | state | task | box |".
$approved = @()
foreach ($line in Get-Content -Encoding UTF8 (Join-Path $root 'docs/gui-screens.md')) {
    $cells = $line -split '\|'
    if ($cells.Count -lt 3 -or $cells[1] -notmatch "``$Id``") { continue }
    $approved = @([regex]::Matches($cells[2], '\b\d\d[a-z]?-[a-z0-9-]+') | ForEach-Object Value)
}
foreach ($name in $approved) {
    if (-not (Test-Path (Join-Path $root ".stitch/designs/$name.png"))) { throw "no .stitch/designs/$name.png" }
}
if ($MapOnly) { return $approved }

cargo build --manifest-path (Join-Path $root 'Cargo.toml') -p tavo-gui --features fake
if ($LASTEXITCODE -ne 0) { throw 'the build failed' }

Add-Type -AssemblyName System.Drawing
Add-Type -Namespace Tavo -Name Win32 -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
[StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out RECT rect);
[DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr window, out RECT rect);
[DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr window, ref POINT point);
[DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr window, IntPtr dc, uint flags);
'@
# Without this, a scaled display reports shrunken window sizes.
[void][Tavo.Win32]::SetProcessDPIAware()

$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$exe = Join-Path $target 'debug/tavo-gui.exe'
$out = Join-Path $root 'target/gui-screens'
New-Item -ItemType Directory -Force $out | Out-Null
$png = Join-Path $out "$Id.png"
$errors = Join-Path $out "$Id.stderr.txt"
Remove-Item -ErrorAction SilentlyContinue $png, (Join-Path $out "$Id.html")

$env:TAVO_INSTANCE = 'dev'
$app = Start-Process -FilePath $exe -ArgumentList '--instance', 'dev', '--screen', $Id -RedirectStandardError $errors -PassThru
try {
    $null = $app.Handle # keeps ExitCode readable after the process is gone
    $deadline = (Get-Date).AddSeconds(30)
    while ($true) {
        if ($app.HasExited) {
            throw "tavo-gui exited with code $($app.ExitCode) before showing a window: $(Get-Content -Raw $errors)"
        }
        $app.Refresh()
        if ($app.MainWindowHandle -ne [IntPtr]::Zero) { break }
        if ((Get-Date) -gt $deadline) { throw 'no window after 30 s' }
        Start-Sleep -Milliseconds 100
    }
    $commandLine = (Get-CimInstance Win32_Process -Filter "ProcessId = $($app.Id)").CommandLine
    if ($commandLine -notmatch "--screen $Id\b") { throw "the app didn't get --screen: $commandLine" }
    Start-Sleep -Seconds 2 # first frames, fonts and entry animations
    $app.Refresh()
    $window = $app.MainWindowHandle

    # PrintWindow draws the whole window, invisible resize borders included: crop to the client area.
    $frame = New-Object Tavo.Win32+RECT
    $client = New-Object Tavo.Win32+RECT
    $origin = New-Object Tavo.Win32+POINT
    [void][Tavo.Win32]::GetWindowRect($window, [ref]$frame)
    [void][Tavo.Win32]::GetClientRect($window, [ref]$client)
    [void][Tavo.Win32]::ClientToScreen($window, [ref]$origin)
    $whole = New-Object System.Drawing.Bitmap ($frame.Right - $frame.Left), ($frame.Bottom - $frame.Top)
    $graphics = [System.Drawing.Graphics]::FromImage($whole)
    $dc = $graphics.GetHdc()
    $printed = [Tavo.Win32]::PrintWindow($window, $dc, 2) # PW_RENDERFULLCONTENT
    $graphics.ReleaseHdc($dc)
    $graphics.Dispose()
    if (-not $printed) { throw 'PrintWindow failed' }
    $area = New-Object System.Drawing.Rectangle ($origin.X - $frame.Left), ($origin.Y - $frame.Top), $client.Right, $client.Bottom
    $shot = $whole.Clone($area, $whole.PixelFormat)
    $whole.Dispose()

    $black = $true
    for ($x = 0; $black -and $x -lt $shot.Width; $x += 16) {
        for ($y = 0; $black -and $y -lt $shot.Height; $y += 16) {
            $pixel = $shot.GetPixel($x, $y)
            $black = ($pixel.R + $pixel.G + $pixel.B) -eq 0
        }
    }
    if ($black) { throw 'the capture is all black' }
    $shot.Save($png, [System.Drawing.Imaging.ImageFormat]::Png)
    $shot.Dispose()
}
finally {
    if (-not $app.HasExited) {
        [void]$app.CloseMainWindow()
        if (-not $app.WaitForExit(5000)) { Stop-Process -Id $app.Id }
    }
    Remove-Item -ErrorAction SilentlyContinue $errors
}

# Single-window designs are 2x with a margin around the 1280-wide window, cropped here. Screens
# 23-27 are composite sheets (as wide as the others, so told apart by number) and shown whole.
$figures = foreach ($name in $approved) {
    $style = 'width:1280px'
    if ([int]$name.Substring(0, 2) -lt 23) {
        $image = [System.Drawing.Image]::FromFile((Join-Path $root ".stitch/designs/$name.png"))
        $width = $image.Width / 2
        $image.Dispose()
        $margin = ($width - 1280) / 2
        $style = "width:${width}px;margin:-${margin}px"
    }
    "<figure><figcaption>Approved: $name</figcaption><div><img src=""../../.stitch/designs/$name.png"" style=""$style""></div></figure>"
}
@"
<!doctype html>
<meta charset="utf-8">
<title>$Id</title>
<style>
body { display: flex; align-items: flex-start; gap: 16px; margin: 16px; background: #888; font: 13px sans-serif; }
figure { flex: none; width: 1280px; margin: 0; }
div { overflow: hidden; }
img { display: block; }
</style>
$($figures -join "`n")
<figure><figcaption>Capture: $Id</figcaption><div><img src="$Id.png" style="width:1280px"></div></figure>
"@ | Set-Content -Encoding UTF8 (Join-Path $out "$Id.html")

Write-Host "wrote $png and $(Join-Path $out "$Id.html")"
