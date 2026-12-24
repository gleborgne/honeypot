# Publishes a version: writes its number in the two workspaces, commits, tags `v<version>` and pushes.
# GitHub then builds the installer and creates the release (.github/workflows/release.yml).
#
#   scripts\release.ps1 0.2.0
#   scripts\release.ps1 0.2.0-beta.1    # marked as a pre-release
#   scripts\release.ps1 0.2.0 -NoPush   # stops before the push, to look at the commit first
param([Parameter(Mandatory)][string]$Version, [switch]$NoPush)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot
Set-Location -LiteralPath $repo

function Invoke-Git { git @args; if ($LASTEXITCODE) { throw "git $args failed: see above." } }

if ($Version -notmatch '^\d+\.\d+\.\d+(-[0-9A-Za-z]+(\.[0-9A-Za-z]+)*)?$') { throw "'$Version' is not a version such as 0.2.0." }
if ((git branch --show-current) -ne 'main') { throw 'A release starts from the main branch.' }
if (git status --porcelain) { throw 'Some changes are not committed: commit them first.' }
Invoke-Git fetch --quiet --tags origin
if (git tag --list "v$Version") { throw "Version $Version already exists." }
if ([int](git rev-list --count 'HEAD..origin/main')) { throw 'GitHub has commits you do not have: run git pull first.' }

# The first `version = "..."` line of each file is the one of the product.
$manifests = 'src\Cargo.toml', 'src\crates\honeypot-desktop\Cargo.toml'
foreach ($manifest in $manifests) {
  $path = Join-Path $repo $manifest
  $text = [IO.File]::ReadAllText($path)
  [IO.File]::WriteAllText($path, ([regex]'(?m)^version = "[^"]*"').Replace($text, "version = `"$Version`"", 1))
  # Cargo writes the new version in the lock file, and changes nothing else in it.
  cargo metadata --format-version 1 --manifest-path $path | Out-Null
  if ($LASTEXITCODE) { throw "Cargo refuses $manifest." }
}

# Nothing to commit when the files already hold this version (the first release).
if (git status --porcelain) {
  Invoke-Git add src/Cargo.toml src/Cargo.lock src/crates/honeypot-desktop/Cargo.toml src/crates/honeypot-desktop/Cargo.lock
  Invoke-Git commit --quiet -m "Release $Version"
}
Invoke-Git tag -a "v$Version" -m "HoneyPot $Version"
if ($NoPush) {
  Write-Host "Ready. To publish: git push --atomic origin main v$Version" -ForegroundColor Yellow
  exit 0
}
Invoke-Git push --atomic origin main "v$Version"
Write-Host "Version $Version is on its way: https://github.com/gleborgne/honeypot/actions" -ForegroundColor Green
