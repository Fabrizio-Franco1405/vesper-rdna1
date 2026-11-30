param(
    [Parameter(Mandatory = $true)]
    [string]$Version
)

$ErrorActionPreference = 'Stop'
$ver = $Version.Trim().TrimStart('v')
if ($ver -notmatch '^\d+\.\d+\.\d+(-[0-9A-Za-z\.-]+)?$') {
    throw "Version must be semantic (e.g. 0.9.1), got '$Version'"
}

$repoRoot = Split-Path -Parent $PSScriptRoot
$parentRoot = Split-Path -Parent $repoRoot

# 1. Canonical root VERSION.txt (read by vesper-gpu build.rs and vesper-launcher build.rs)
Set-Content -Path (Join-Path $repoRoot 'VERSION.txt') -Value $ver -Encoding ascii

# 2. Vesper workspace Cargo.toml
$vesperCargo = Join-Path $repoRoot 'Cargo.toml'
if (Test-Path $vesperCargo) {
    $raw = Get-Content -Raw $vesperCargo
    $raw = [regex]::Replace($raw, '(?ms)(\[workspace\.package\][^\[]*?version\s*=\s*")[^"]+(")', "`${1}$ver`${2}", 1)
    Set-Content -Path $vesperCargo -Value $raw -NoNewline -Encoding utf8
}

# 3. Sibling vesper-launcher manifests (package.json, Cargo.toml, tauri.conf.json)
$launcherDir = Join-Path $parentRoot 'vesper-launcher'
if (Test-Path $launcherDir) {
    $pkgJson = Join-Path $launcherDir 'package.json'
    if (Test-Path $pkgJson) {
        $raw = Get-Content -Raw $pkgJson
        $raw = [regex]::Replace($raw, '("version"\s*:\s*")[^"]+(")', "`${1}$ver`${2}", 1)
        Set-Content -Path $pkgJson -Value $raw -NoNewline -Encoding utf8
    }
    $tauriCargo = Join-Path $launcherDir 'src-tauri\Cargo.toml'
    if (Test-Path $tauriCargo) {
        $raw = Get-Content -Raw $tauriCargo
        $raw = [regex]::Replace($raw, '(?ms)(\[package\][^\[]*?version\s*=\s*")[^"]+(")', "`${1}$ver`${2}", 1)
        Set-Content -Path $tauriCargo -Value $raw -NoNewline -Encoding utf8
    }
    $tauriConf = Join-Path $launcherDir 'src-tauri\tauri.conf.json'
    if (Test-Path $tauriConf) {
        $raw = Get-Content -Raw $tauriConf
        $raw = [regex]::Replace($raw, '("version"\s*:\s*")[^"]+(")', "`${1}$ver`${2}", 1)
        Set-Content -Path $tauriConf -Value $raw -NoNewline -Encoding utf8
    }
}

Write-Host "Synchronized Vesper version to v$ver across VERSION.txt, vesper/Cargo.toml, and vesper-launcher."
Write-Host "Next: rebuild vesper.exe & VesperLauncher.exe, commit, and tag v$ver on GitHub Releases."
