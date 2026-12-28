# Builds the phone page, the service, the dictation and the desktop app, then opens the app. The app starts the service
# itself, and stops it on quit. For the person at the machine: an agent uses drive-hidden.ps1 instead. `start.cmd`, at the top of the
# repository, runs this script on a double-click.
#
# Arguments go to the app:
#   scripts\start.ps1 --mock --lang en
$ErrorActionPreference = 'Stop'
$src = Join-Path (Split-Path $PSScriptRoot) 'src'
$desktop = Join-Path $src 'crates\honeypot-desktop'

# The build folder depends on the machine (CARGO_TARGET_DIR, Cargo config): Cargo knows it.
Push-Location -LiteralPath $desktop
try { $metadata = cargo metadata --no-deps --format-version 1 } finally { Pop-Location }
if ($LASTEXITCODE) { exit 1 }
$exe = Join-Path ($metadata | ConvertFrom-Json).target_directory 'debug\honeypot-desktop.exe'

# Windows locks the file of a running program, so the build could not replace it.
if (Get-Process honeypot-desktop -ErrorAction SilentlyContinue | Where-Object Path -eq $exe) {
  Write-Host 'HoneyPot is already running. Quit it from its icon near the clock, then start again.' -ForegroundColor Yellow
  exit 1
}

# Cargo does not build the phone page: the service serves what is in mobile-web\dist, however old.
if (Get-Command npm -ErrorAction SilentlyContinue) {
  Write-Host 'Building the phone page...' -ForegroundColor Cyan
  Push-Location -LiteralPath (Join-Path $src 'mobile-web')
  try {
    # npm writes this file at the end of an install: older than the list of packages, it is out of date.
    $installed = Get-Item 'node_modules\.package-lock.json' -Force -ErrorAction SilentlyContinue
    $failed = $false
    if (-not $installed -or $installed.LastWriteTime -lt (Get-Item 'package-lock.json').LastWriteTime) {
      npm ci
      $failed = $LASTEXITCODE -ne 0
    }
    if (-not $failed) {
      npm run build
      $failed = $LASTEXITCODE -ne 0
    }
  } finally { Pop-Location }
  if ($failed) { Write-Host 'The build of the phone page failed: see above.' -ForegroundColor Red; exit 1 }
} else {
  Write-Host 'Node.js is not installed: the phone page is not built again, and a phone may show an old one.' -ForegroundColor Yellow
}

foreach ($build in @{ Name = 'service'; Dir = $src; Package = 'honeypot-cli' },
                   @{ Name = 'dictation'; Dir = $desktop; Package = 'honeypot-listener' },
                   @{ Name = 'app'; Dir = $desktop; Package = 'honeypot-desktop' }) {
  Write-Host "Building the $($build.Name)..." -ForegroundColor Cyan
  Push-Location -LiteralPath $build.Dir
  try { cargo build -p $build.Package } finally { Pop-Location }
  if ($LASTEXITCODE) { Write-Host "The build of the $($build.Name) failed: see above." -ForegroundColor Red; exit 1 }
}

# No console of its own, and not tied to this one: closing this terminal leaves the app open.
$info = New-Object Diagnostics.ProcessStartInfo $exe
$info.Arguments = ($args | ForEach-Object { if ("$_" -match '\s') { "`"$_`"" } else { "$_" } }) -join ' '
$info.UseShellExecute = $false
$info.CreateNoWindow = $true
$info.WorkingDirectory = $desktop
[void][Diagnostics.Process]::Start($info)
Write-Host 'HoneyPot is starting.' -ForegroundColor Green
