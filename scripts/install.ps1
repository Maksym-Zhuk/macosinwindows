# Builds the shell and installs it for the current user: a copy in
# %LOCALAPPDATA%\Programs\macosinwindows and a Start menu shortcut.
# Nothing else in the system changes; autostart is a switch in the shell's own
# settings. Undo with uninstall.ps1.

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$target = Join-Path $env:LOCALAPPDATA 'Programs\macosinwindows'
$exe = Join-Path $target 'macosinwindows.exe'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'macosinwindows.lnk'

# A running copy holds its file.
if (Get-Process macosinwindows -ErrorAction SilentlyContinue | Where-Object Path -eq $exe) {
    throw 'The installed shell is running. Exit it first (Ctrl+Alt+Shift+Q).'
}

Push-Location $root
try {
    cargo build --release -p shell
    if ($LASTEXITCODE -ne 0) { throw 'The build failed.' }
} finally {
    Pop-Location
}

New-Item -ItemType Directory -Force $target | Out-Null
Copy-Item (Join-Path $root 'target\release\macosinwindows.exe') $exe -Force

$link = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
$link.TargetPath = $exe
$link.WorkingDirectory = $target
# The icon is embedded in the executable.
$link.IconLocation = "$exe,0"
$link.Description = 'macosinwindows'
$link.Save()

Write-Host "Installed to $target"
Write-Host "Start it from the Start menu: macosinwindows"
