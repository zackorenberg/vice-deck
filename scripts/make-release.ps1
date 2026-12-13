<#
.SYNOPSIS
  Build the launcher and package it into a folder and zip to copy to another PC.

.DESCRIPTION
  Creates dist-release\playthrough-launcher-<version>-<branch>-<commit>\ with:
    playthrough-launcher.exe, portable.flag, README.md, CHANGELOG.md, docs\, VERSION.txt, scripts\ (download scripts)
  and zips it next to the folder. No config, players, saves or logs are included.

.PARAMETER SkipTests   Don't run cargo test first.
.PARAMETER SkipBuild   Package the exe already in src-tauri\target\release.
.PARAMETER NoPortable  Leave out portable.flag (data then goes to %APPDATA%\playthrough-launcher).
.PARAMETER AllowDirty  Package even with uncommitted changes (the name gets "-dirty").

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File scripts\make-release.ps1
#>
[CmdletBinding()]
param(
    [switch]$SkipTests,
    [switch]$SkipBuild,
    [switch]$NoPortable,
    [switch]$AllowDirty
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo

function Step($text) { Write-Host "==> $text" -ForegroundColor Cyan }

# --- version and source state ---
$version = (Get-Content (Join-Path $repo 'package.json') -Raw | ConvertFrom-Json).version
$branch = 'nogit'; $commit = 'nogit'; $dirty = $false
if (Get-Command git -ErrorAction SilentlyContinue) {
    $branch = (git rev-parse --abbrev-ref HEAD).Trim()
    $commit = (git rev-parse --short HEAD).Trim()
    $dirty = [bool](git status --porcelain)
}
if ($dirty -and -not $AllowDirty) {
    throw "There are uncommitted changes. Commit them, or run again with -AllowDirty."
}
# Every build gets its own version: the three version fields must agree, and a version already
# tagged on another commit is refused (bump it with scripts\bump-version.ps1).
$cargoVersion = (Select-String -Path (Join-Path $repo 'src-tauri\Cargo.toml') -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$tauriVersion = (Get-Content (Join-Path $repo 'src-tauri\tauri.conf.json') -Raw | ConvertFrom-Json).version
if ($cargoVersion -ne $version -or $tauriVersion -ne $version) {
    throw "Versions differ: package.json $version, Cargo.toml $cargoVersion, tauri.conf.json $tauriVersion. Run scripts\bump-version.ps1."
}
if ($commit -ne 'nogit') {
    $eap = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
    $tagged = git rev-parse -q --verify "refs/tags/v$version^{commit}" 2>$null
    $ErrorActionPreference = $eap
    if ($tagged -and -not (git rev-parse HEAD).Trim().Equals("$tagged".Trim())) {
        throw "Version $version is already used by commit $($tagged.Substring(0,7)). Bump it: scripts\bump-version.ps1 -Version <new>."
    }
}
$safeBranch = ($branch -replace '[^A-Za-z0-9._-]', '-')
$name = "playthrough-launcher-$version-$safeBranch-$commit" + $(if ($dirty) { '-dirty' } else { '' })

# --- tests and build ---
if (-not $SkipTests) {
    Step 'Running tests (cargo test)'
    Push-Location (Join-Path $repo 'src-tauri')
    try {
        cargo test --quiet
        if ($LASTEXITCODE -ne 0) { throw "Tests failed." }
    } finally { Pop-Location }
}
if (-not $SkipBuild) {
    Step 'Installing front-end packages'
    npx --yes pnpm@10 install --frozen-lockfile
    if ($LASTEXITCODE -ne 0) { throw "pnpm install failed." }
    Step 'Building the release exe (tauri build)'
    npx --yes pnpm@10 tauri build
    if ($LASTEXITCODE -ne 0) { throw "Build failed." }
}
$exe = Join-Path $repo 'src-tauri\target\release\playthrough-launcher.exe'
if (-not (Test-Path $exe)) { throw "No built exe at $exe. Run without -SkipBuild." }

# --- package ---
$out = Join-Path $repo 'dist-release'
$dir = Join-Path $out $name
$zip = "$dir.zip"
if (Test-Path $dir) {
    # An earlier package of the same commit: keep it, under a timestamped name.
    Rename-Item $dir "$name-old-$(Get-Date -Format yyyyMMdd-HHmmss)"
}
if (Test-Path $zip) {
    Rename-Item $zip "$name-old-$(Get-Date -Format yyyyMMdd-HHmmss).zip"
}
New-Item -ItemType Directory -Force $dir | Out-Null

Step "Packaging $name"
Copy-Item $exe $dir
Copy-Item (Join-Path $repo 'README.md') $dir
Copy-Item (Join-Path $repo 'CHANGELOG.md') $dir
Copy-Item (Join-Path $repo 'docs') (Join-Path $dir 'docs') -Recurse
# The download scripts (the launcher itself downloads nothing).
$scripts = Join-Path $dir 'scripts'
New-Item -ItemType Directory -Force $scripts | Out-Null
Copy-Item (Join-Path $repo 'release-scripts\*') $scripts
if (-not $NoPortable) {
    Set-Content -Path (Join-Path $dir 'portable.flag') -Value 'Keep the launcher''s data in this folder.' -Encoding ascii
}
$sha = (Get-FileHash $exe -Algorithm SHA256).Hash.ToLower()
@"
Playthrough Launcher $version
Branch:   $branch
Commit:   $commit$(if ($dirty) { ' (with uncommitted changes)' })
Built:    $((Get-Item $exe).LastWriteTime.ToString('yyyy-MM-dd HH:mm:ss'))
Packaged: $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss') on $env:COMPUTERNAME
Portable: $(-not $NoPortable)
SHA-256 of playthrough-launcher.exe:
$sha

Unzip anywhere and run playthrough-launcher.exe. Needs the WebView2 runtime (part of
Windows 10 and 11). See docs\USER-GUIDE.md, "Testing sync on a second PC".
"@ | Set-Content -Path (Join-Path $dir 'VERSION.txt') -Encoding utf8

Compress-Archive -Path $dir -DestinationPath $zip -CompressionLevel Optimal
if ($commit -ne 'nogit' -and -not $dirty) {
    $eap = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
    $has = git rev-parse -q --verify "refs/tags/v$version" 2>$null
    $ErrorActionPreference = $eap
    if (-not $has) { git tag -a "v$version" -m "Playthrough Launcher $version" | Out-Null; Step "Tagged v$version" }
}

$size = '{0:N1} MB' -f ((Get-Item $zip).Length / 1MB)
Step 'Done'
Write-Host "Folder: $dir"
Write-Host "Zip:    $zip ($size)"
Write-Host "Exe SHA-256: $sha"
