# Removes what install.ps1 put in place, the shell's autostart entry, and
# brings the taskbar back. Settings and logs stay unless -Purge is given.

param(
    # Also delete the settings and the logs.
    [switch]$Purge
)

$ErrorActionPreference = 'Stop'

$target = Join-Path $env:LOCALAPPDATA 'Programs\macosinwindows'
$exe = Join-Path $target 'macosinwindows.exe'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'macosinwindows.lnk'
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'

if (Get-Process macosinwindows -ErrorAction SilentlyContinue | Where-Object Path -eq $exe) {
    throw 'The installed shell is running. Exit it first (Ctrl+Alt+Shift+Q).'
}

# In case an earlier run was killed with the taskbar hidden.
if (Test-Path $exe) {
    Start-Process $exe -ArgumentList '--restore-taskbar' -Wait
}

# Only an autostart entry that points here.
$entry = (Get-ItemProperty $run -ErrorAction SilentlyContinue).macosinwindows
if ($entry -and $entry.Contains($target)) {
    Remove-ItemProperty $run -Name macosinwindows
}

if (Test-Path $shortcut) { Remove-Item $shortcut }
if (Test-Path $target) { Remove-Item $target -Recurse }

if ($Purge) {
    foreach ($folder in @($env:APPDATA, $env:LOCALAPPDATA)) {
        $data = Join-Path $folder 'macosinwindows'
        if (Test-Path $data) { Remove-Item $data -Recurse }
    }
}

Write-Host 'Removed.'
