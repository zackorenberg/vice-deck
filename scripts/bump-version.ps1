<#
.SYNOPSIS
  Set the launcher's version in package.json, src-tauri\Cargo.toml and src-tauri\tauri.conf.json.

.DESCRIPTION
  Every build handed out gets its own version, 0.Minor.Revision (see CHANGELOG.md): a feature
  or change raises Minor (0.8.0 -> 0.9.0), a bug fix on that build raises Revision (0.8.0 -> 0.8.1). make-release.ps1 refuses
  a version already tagged on another commit.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File scripts\bump-version.ps1 -Version 0.7.0
#>
param([Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?$')][string]$Version)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$git = git -C $repo rev-parse -q --verify "refs/tags/v$Version" 2>$null
if ($LASTEXITCODE -eq 0 -and $git) { throw "v$Version is already a tag: pick another version." }
foreach ($f in @('package.json', 'src-tauri\tauri.conf.json')) {
    $p = Join-Path $repo $f
    $t = Get-Content $p -Raw
    $t = [regex]::Replace($t, '(?m)^(\s*"version":\s*")[^"]+(")', "`${1}$Version`${2}", 1)
    [IO.File]::WriteAllText($p, $t)
}
$p = Join-Path $repo 'src-tauri\Cargo.toml'
$t = [regex]::Replace((Get-Content $p -Raw), '(?m)^version = "[^"]+"', "version = ""$Version""", 1)
[IO.File]::WriteAllText($p, $t)
$ErrorActionPreference = "Continue"
Push-Location (Join-Path $repo "src-tauri"); try { cargo update -p vice-deck --offline 2>&1 | Out-Null } finally { Pop-Location }
Write-Host "Version set to $Version. Add it to CHANGELOG.md, commit, then make the release."
