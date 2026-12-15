# Prints an MSI's name, version, upgrade code, files, custom actions, dialogs and exit-page checkbox. Read-only.
# Usage: mise run package:check [-- <path to an .msi>]   (default: the newest dist/*.msi)
param([string]$Msi)
$ErrorActionPreference = 'Stop'
if (-not $Msi) {
    $Msi = (Get-ChildItem (Join-Path $PSScriptRoot '..\dist') -Filter *.msi -Recurse |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1).FullName
}
if (-not $Msi) { throw 'no .msi found in dist/' }
$Msi = (Resolve-Path $Msi).Path
$installer = New-Object -ComObject WindowsInstaller.Installer
$db = $installer.GetType().InvokeMember('OpenDatabase', 'InvokeMethod', $null, $installer, @($Msi, 0))
function Query($sql) {
    $view = $db.GetType().InvokeMember('OpenView', 'InvokeMethod', $null, $db, @($sql))
    $view.GetType().InvokeMember('Execute', 'InvokeMethod', $null, $view, $null) | Out-Null
    while ($record = $view.GetType().InvokeMember('Fetch', 'InvokeMethod', $null, $view, $null)) {
        $count = $record.GetType().InvokeMember('FieldCount', 'GetProperty', $null, $record, $null)
        $row = foreach ($i in 1..$count) { $record.GetType().InvokeMember('StringData', 'GetProperty', $null, $record, @($i)) }
        Write-Output -NoEnumerate ([string[]]@($row))
    }
    $view.GetType().InvokeMember('Close', 'InvokeMethod', $null, $view, $null) | Out-Null
}
Write-Host "MSI: $Msi"
foreach ($name in 'ProductName', 'ProductVersion', 'UpgradeCode') {
    $value = Query "SELECT Value FROM Property WHERE Property='$name'" | ForEach-Object { $_[0] }
    Write-Host ("{0}: {1}" -f $name, $value)
}
Write-Host 'Files:'
Query 'SELECT FileName, FileSize FROM File' | ForEach-Object { Write-Host ("  {0}  ({1} bytes)" -f $_[0], $_[1]) }
Write-Host 'Custom actions (Type: 0x40 set = failures are ignored; 0x80 set = runs asynchronously):'
Query 'SELECT Action, Type, Target FROM CustomAction' | ForEach-Object { Write-Host ("  {0}  type {1}  {2}" -f $_[0], $_[1], $_[2]) }
Write-Host 'Dialogs:'
Query 'SELECT Dialog FROM Dialog' | ForEach-Object { Write-Host ("  {0}" -f $_[0]) }
Write-Host 'Exit page checkbox:'
Query "SELECT Property, Value FROM Property WHERE Property='WIXUI_EXITDIALOGOPTIONALCHECKBOX'" | ForEach-Object { Write-Host ("  {0} = {1}" -f $_[0], $_[1]) }
Query "SELECT Condition FROM ControlCondition WHERE Dialog_='ExitDialog' AND Control_='OptionalCheckBox'" | ForEach-Object { Write-Host ("  shown/enabled when: {0}" -f $_[0]) }
