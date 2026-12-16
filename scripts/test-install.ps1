# Tests the Tavo MSI end to end: silent install, upgrade over a running daemon, a refused downgrade,
# uninstall with the autostart task registered, then install and uninstall with no task.
# Run it yourself in an ELEVATED PowerShell, and read it first: it installs to Program Files,
# registers the "tavo" Task Scheduler task and stops every Tavo process. It uninstalls whatever it
# installed, even if a check fails, so the PC ends as it started. Agents never run it.
#
#   mise run package:msi
#   (build the newer MSI: temporarily bump [workspace.package] version in Cargo.toml, run
#    mise run package:msi, copy dist\*.msi to dist\newer\, then revert the version)
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\test-install.ps1 `
#       -Msi dist\tavo-gui_0.1.0_x64_en-US.msi -NewerMsi dist\newer\tavo-gui_0.1.1_x64_en-US.msi
# (-Version and -NewerVersion say which versions those two are; they default to 0.1.0 and 0.1.1.
#  Any file name works: the script only reads the paths you give it.)
#
# What it does NOT cover, because it installs silently (/qn) and a silent install shows no exit page.
# Check these by hand:
#   (a) Run the MSI by double-click, leave "Launch Tavo" ticked, finish, then in Task Manager's
#       Details tab (add the "Elevated" column) confirm tavo-gui.exe is NOT elevated. Run it again
#       with the box unticked and confirm nothing starts. Uninstall from Installed apps and confirm
#       the exit page has no "Launch Tavo" box.
#   (b) Repeat (a) as a standard user, giving another admin's credentials at the UAC prompt, and
#       confirm the window starts as the signed-in user (Details tab, User name column).
#
#   (c) Uninstall from Settings > Installed apps as a standard user with admin credentials: count the UAC
#       prompts (one, for the uninstall itself) and confirm Task Scheduler no longer has the "tavo" task
#       after turning autostart on first (tavo daemon autostart on).
#   (d) Look at the installer by eye: double-click the MSI, check the start page shows the Tavo artwork and the
#       install folder above an "Install" button, "Change..." opens the folder picker, and no black console window
#       flashes while it installs or uninstalls.
#
# The tavod it starts for the upgrade check runs on instance "dev", which never opens a real device.
#
# Its log is $env:TEMP\tavo-install-<timestamp>.log (a new one every run), next to one msiexec log
# per step. The logs hold local paths and your user name: read them before you share them.
param(
    [Parameter(Mandatory)][string]$Msi,
    [Parameter(Mandatory)][string]$NewerMsi,
    [string]$Version = '0.1.0',
    [string]$NewerVersion = '0.1.1'
)
$ErrorActionPreference = 'Stop'

$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
if (-not ([Security.Principal.WindowsPrincipal]$identity).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Run this in an elevated PowerShell (Run as administrator).'
}
$Msi = (Resolve-Path $Msi).Path
$NewerMsi = (Resolve-Path $NewerMsi).Path

$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$log = Join-Path $env:TEMP "tavo-install-$stamp.log"
Start-Transcript -Path $log | Out-Null
Write-Host "Log: $log"

$installDir = Join-Path $env:ProgramFiles 'Tavo'
$exes = 'tavo-gui.exe', 'tavod.exe', 'tavo-tray.exe', 'tavo.exe'
$processNames = 'tavo', 'tavod', 'tavo-tray', 'tavo-gui'
$task = 'tavo'
$results = [System.Collections.Generic.List[object]]::new()
# Only used for the "user data kept" markers; Tavo's own files in these folders are never touched.
$dataDirs = @($env:APPDATA, $env:LOCALAPPDATA) | ForEach-Object { Join-Path $_ 'tavo' }
$markers = @()
$createdDirs = @()
# Set just before the first install. The cleanup removes a product only when this script installed
# it: a Tavo that was already there is never touched.
$ours = $false

function Check([string]$name, [bool]$ok, [string]$evidence) {
    $results.Add([pscustomobject]@{ Name = $name; Ok = $ok })
    Write-Host ("{0}  {1}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name)
    if ($evidence) { Write-Host "      $evidence" }
}

# Runs a native command without PowerShell turning its stderr into an error.
function Native([string]$program, [string[]]$arguments) {
    $old = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    $out = (& $program @arguments 2>&1 | Out-String).Trim()
    $code = $LASTEXITCODE
    $ErrorActionPreference = $old
    [pscustomobject]@{ Code = $code; Out = $out }
}

function Msiexec([string]$what, [string]$verb, [string]$package) {
    $msiLog = Join-Path $env:TEMP "tavo-msi-$stamp-$what.log"
    $p = Start-Process msiexec.exe -ArgumentList "$verb `"$package`" /qn /l*v `"$msiLog`"" -Wait -PassThru
    Write-Host "      msiexec $verb ($what) exit $($p.ExitCode), log $msiLog"
    $p.ExitCode
}

# The installed product, from the uninstall list, or $null.
function Installed {
    Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*' -ErrorAction SilentlyContinue |
        Where-Object { $_.DisplayName -eq 'Tavo' } | Select-Object -First 1
}

function TaskExists { (Native 'schtasks.exe' @('/Query', '/TN', $task)).Code -eq 0 }

function TavoProcesses { @(Get-Process -Name $processNames -ErrorAction SilentlyContinue) }

# Waits up to $seconds for no Tavo process to run.
function WaitGone([int]$seconds = 10) {
    for ($i = 0; $i -lt $seconds * 2; $i++) {
        if ((TavoProcesses).Count -eq 0) { return $true }
        Start-Sleep -Milliseconds 500
    }
    $false
}

function CliVersion { (Native (Join-Path $installDir 'tavo.exe') @('--version')).Out }

try {
    # 1. A clean start.
    $before = Installed
    Check 'not installed before the test' ($null -eq $before) $(if ($before) { "Tavo $($before.DisplayVersion) is installed: uninstall it first" })
    if ($before) { throw 'Tavo is already installed.' }
    if (TaskExists) { throw "A scheduled task named '$task' exists: remove it first." }
    if ((TavoProcesses).Count -gt 0) { throw 'A Tavo process is running: stop it first.' }

    # A marker in each data folder, so the "kept" check at the end can always fail. A folder that
    # doesn't exist yet is made for this and removed again if it ends up empty.
    foreach ($dir in $dataDirs) {
        if (-not (Test-Path $dir)) {
            New-Item -ItemType Directory $dir | Out-Null
            $createdDirs += $dir
        }
        $marker = Join-Path $dir ".install-test-marker-$stamp"
        Set-Content $marker 'kept?'
        $markers += $marker
    }

    # 2. Silent install: files are there, and nothing started (a silent install shows no exit page).
    $ours = $true
    $code = Msiexec 'install' '/i' $Msi
    Check 'install exits 0' ($code -eq 0) "exit $code"
    Check "the installed version is $Version" ((Installed).DisplayVersion -eq $Version) "installed version: $((Installed).DisplayVersion)"
    foreach ($exe in $exes) { Check "$exe is in Program Files" (Test-Path (Join-Path $installDir $exe)) (Join-Path $installDir $exe) }
    Check "tavo.exe --version says $Version" ((CliVersion) -match [regex]::Escape($Version)) (CliVersion)
    Start-Sleep -Seconds 5
    Check 'a silent install starts no Tavo process' ((TavoProcesses).Count -eq 0) (($(TavoProcesses) | ForEach-Object Name) -join ',')
    Check 'a silent install registers no scheduled task' (-not (TaskExists)) ''

    # 3. Upgrade while a daemon runs. Instance "dev" never opens a real device.
    $old = $env:TAVO_INSTANCE
    $env:TAVO_INSTANCE = 'dev'
    try { $daemon = Start-Process (Join-Path $installDir 'tavod.exe') -WindowStyle Hidden -PassThru }
    finally { if ($null -eq $old) { Remove-Item Env:TAVO_INSTANCE } else { $env:TAVO_INSTANCE = $old } }
    Start-Sleep -Seconds 3
    Check 'the dev daemon runs before the upgrade' ($null -ne (Get-Process -Id $daemon.Id -ErrorAction SilentlyContinue)) "pid $($daemon.Id)"
    $code = Msiexec 'upgrade' '/i' $NewerMsi
    Check 'upgrade exits 0 (not 3010: no restart needed)' ($code -eq 0) "exit $code"
    $now = Installed
    Check "the installed version is now $NewerVersion" ($null -ne $now -and $now.DisplayVersion -eq $NewerVersion) "installed version: $($now.DisplayVersion)"
    Check "tavo.exe --version says $NewerVersion" ((CliVersion) -match [regex]::Escape($NewerVersion)) (CliVersion)
    Check 'the old daemon is gone after the upgrade' ($null -eq (Get-Process -Id $daemon.Id -ErrorAction SilentlyContinue)) ''
    Check 'the upgrade starts no Tavo process' (WaitGone 5) ''

    # 4. The control: an older MSI must be refused.
    $code = Msiexec 'downgrade' '/i' $Msi
    Check 'CONTROL: installing the older MSI over the newer one fails' ($code -ne 0) "exit $code (must not be 0)"
    Check 'CONTROL: the installed version is still the newer one' ((Installed).DisplayVersion -eq $NewerVersion) "installed version: $((Installed).DisplayVersion)"

    # 5. Uninstall with the autostart task registered.
    $auto = Native (Join-Path $installDir 'tavo.exe') @('daemon', 'autostart', 'on')
    Check "autostart on registers task '$task'" (TaskExists) $auto.Out
    $code = Msiexec 'uninstall' '/x' $NewerMsi
    Check 'uninstall exits 0' ($code -eq 0) "exit $code"
    Check 'the install folder is gone' (-not (Test-Path $installDir)) $installDir
    Check "task '$task' is gone" (-not (TaskExists)) ''
    Check 'no Tavo process is left' (WaitGone 5) ''
    Check 'the product is gone from Installed apps' ($null -eq (Installed)) ''
    foreach ($marker in $markers) { Check "user data kept: $(Split-Path $marker -Parent)" (Test-Path $marker) '' }

    # 6. Install and uninstall again with no task: the uninstall must still succeed.
    $code = Msiexec 'reinstall' '/i' $Msi
    Check 'second install exits 0' ($code -eq 0) "exit $code"
    $code = Msiexec 'uninstall-no-task' '/x' $Msi
    Check 'uninstall with no autostart task exits 0' ($code -eq 0) "exit $code"
    Check 'the install folder is gone (no task)' (-not (Test-Path $installDir)) $installDir
}
finally {
    # Leave the PC as it started, whatever failed above.
    $left = if ($ours) { Installed }
    if ($left) {
        Write-Host "Cleaning up: uninstalling Tavo $($left.DisplayVersion)"
        $code = $left.PSChildName
        Start-Process msiexec.exe -ArgumentList "/x $code /qn /l*v `"$env:TEMP\tavo-msi-$stamp-cleanup.log`"" -Wait | Out-Null
    }
    if ($ours -and (TaskExists)) { Native 'schtasks.exe' @('/Delete', '/TN', $task, '/F') | Out-Null }
    foreach ($marker in $markers) { Remove-Item $marker -ErrorAction SilentlyContinue }
    foreach ($dir in $createdDirs) {
        if ((Test-Path $dir) -and -not (Get-ChildItem $dir -Force)) { Remove-Item $dir -ErrorAction SilentlyContinue }
    }
    $failed = @($results | Where-Object { -not $_.Ok })
    Write-Host ''
    Write-Host ("{0} of {1} checks passed. Log: {2}" -f ($results.Count - $failed.Count), $results.Count, $log)
    Stop-Transcript | Out-Null
}
if ($failed.Count -gt 0) { exit 1 }
