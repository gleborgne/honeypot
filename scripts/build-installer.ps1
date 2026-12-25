# Builds the Windows installer: dist\HoneyPot-<version>-windows-x64-setup.exe, and its .sha256 next to it.
# The release workflow (.github/workflows/release.yml) runs this same script.
#
#   scripts\build-installer.ps1                     # needs Inno Setup 6: winget install JRSoftware.InnoSetup
#   scripts\build-installer.ps1 -Iscc D:\inno\ISCC.exe
param([string]$Iscc)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot
$src = Join-Path $repo 'src'
$desktop = Join-Path $src 'crates\honeypot-desktop'
$dist = Join-Path $repo 'dist'

if (-not $Iscc) {
  $Iscc = @("${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
            "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
  if (-not $Iscc) { throw 'Inno Setup 6 not found. Install it: winget install JRSoftware.InnoSetup' }
}

# The service embeds the phone page: it is built first.
Write-Host 'Building the phone page...' -ForegroundColor Cyan
Push-Location -LiteralPath (Join-Path $src 'mobile-web')
try {
  npm ci | Out-Host
  if ($LASTEXITCODE) { throw 'The packages of the phone page cannot be installed: see above.' }
  npm run build | Out-Host
  if ($LASTEXITCODE -or -not (Test-Path 'dist\index.html')) { throw 'The build of the phone page failed: see above.' }
} finally { Pop-Location }

# The Visual C++ runtime goes inside the programs: a new PC does not have it.
$flagsBefore = $env:RUSTFLAGS
$env:RUSTFLAGS = "$flagsBefore -C target-feature=+crt-static".Trim()

# Builds one package and returns its description by Cargo (version, build folder).
function Build-Package([string]$Folder, [string]$Package) {
  Write-Host "Building $Package..." -ForegroundColor Cyan
  Push-Location -LiteralPath $Folder
  try {
    cargo build --release --locked -p $Package | Out-Host
    if ($LASTEXITCODE) { throw "The build of $Package failed: see above." }
    $metadata = cargo metadata --no-deps --locked --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE) { throw "Cargo cannot describe $Package." }
  } finally { Pop-Location }
  @{ Version = ($metadata.packages | Where-Object name -eq $Package).version
     Release = Join-Path $metadata.target_directory 'release' }
}

try {
  $cli = Build-Package $src 'honeypot-cli'
  $app = Build-Package $desktop 'honeypot-desktop'
  $listener = Build-Package $desktop 'honeypot-listener'
} finally { $env:RUSTFLAGS = $flagsBefore }
if ($cli.Version -ne $app.Version) {
  throw "The service is $($cli.Version) and the app $($app.Version): use scripts\release.ps1 to change the version."
}

New-Item -ItemType Directory -Force $dist | Out-Null
$version = $app.Version
& $Iscc /Qp "/O$dist" "/DAppVersion=$version" "/DVersionNumbers=$($version -replace '-.*')" `
  "/DAppExe=$(Join-Path $app.Release 'honeypot-desktop.exe')" "/DCliExe=$(Join-Path $cli.Release 'honeypot.exe')" `
  "/DListenerDir=$($listener.Release)" (Join-Path $repo 'installer\honeypot.iss') | Out-Host
if ($LASTEXITCODE) { throw 'Inno Setup failed: see above.' }

$setup = Join-Path $dist "HoneyPot-$version-windows-x64-setup.exe"
$hash = (Get-FileHash $setup -Algorithm SHA256).Hash.ToLower()
Set-Content "$setup.sha256" "$hash  $(Split-Path $setup -Leaf)"
Write-Host "Installer ready: $setup" -ForegroundColor Green
