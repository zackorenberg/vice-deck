<#
.SYNOPSIS
Downloads the runtime files a larp or VODKA install loads, from their publishers, and checks
every file's SHA-256 against runtimes.json before putting it in place.

.DESCRIPTION
The Playthrough Launcher never downloads anything itself. Its install check says what is
missing; this script fetches it when you run it.

Each component goes into a folder beside the layer's exe (D3D12\, dlss\, streamline\, mfg\,
fsr\, xess\; SDL3.dll goes beside the exe). Files already there with the right hash are left
alone. A file with a different hash is renamed to <name>.old-<time> before the new one is put in.

.PARAMETER Destination
The folder holding vodka.exe or larp.exe. Asked for when left out.

.PARAMETER Components
Any of D3D12, DLSS, DLSSRR, Streamline, MFG, FSR, XeSS, SDL3. Default: all of them.

.PARAMETER List
Only show what is installed and what is missing.

.EXAMPLE
.\get-runtimes.ps1 -Destination D:\Games\vodka-v0.7.0\target\release
.EXAMPLE
.\get-runtimes.ps1 -Destination D:\Games\vodka -Components SDL3,FSR
#>
[CmdletBinding(SupportsShouldProcess)]
param(
    [string]$Destination,
    [string[]]$Components = @('D3D12', 'DLSS', 'DLSSRR', 'Streamline', 'MFG', 'FSR', 'XeSS', 'SDL3'),
    [switch]$List
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$manifest = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'runtimes.json') -Raw | ConvertFrom-Json
$known = @{}
foreach ($c in $manifest.components) { $known[$c.id.ToLowerInvariant()] = $c }

if (-not $Destination) {
    $Destination = (Read-Host 'Folder holding vodka.exe or larp.exe').Trim().Trim('"')
}
$Destination = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Destination)
if (-not (Test-Path -LiteralPath $Destination -PathType Container)) {
    throw "No folder at '$Destination'."
}
if (-not (Test-Path -LiteralPath (Join-Path $Destination 'vodka.exe')) -and
    -not (Test-Path -LiteralPath (Join-Path $Destination 'larp.exe'))) {
    Write-Warning "Neither vodka.exe nor larp.exe is in '$Destination'. The files are put there anyway."
}

$wanted = foreach ($name in ($Components | ForEach-Object { $_ -split ',' } | Where-Object { $_ })) {
    $c = $known[$name.Trim().ToLowerInvariant()]
    if (-not $c) { throw "Unknown component '$name'. Known: $($manifest.components.id -join ', ')." }
    $c
}

function Get-Problem([string]$Path, [string]$Sha256, [string]$Signer) {
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) { return 'missing' }
    $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash
    if ($actual -ne $Sha256.ToUpperInvariant()) { return "different file (SHA-256 $actual)" }
    if ($Signer -and [IO.Path]::GetExtension($Path) -eq '.dll') {
        $sig = Get-AuthenticodeSignature -LiteralPath $Path
        if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch ('^CN=' + [regex]::Escape($Signer) + '(,|$)')) {
            return "signature is not a valid one from $Signer ($($sig.Status))"
        }
    }
    return $null
}

function Save-Url([string]$Uri, [string]$Path) {
    $curl = Get-Command curl.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($curl) {
        & $curl.Source --location --fail --silent --show-error --retry 2 --proto '=https' --proto-redir '=https' --output $Path $Uri
        if ($LASTEXITCODE -ne 0) { throw "Download failed: $Uri (curl exit $LASTEXITCODE)" }
    } else {
        Invoke-WebRequest -Uri $Uri -OutFile $Path -UseBasicParsing
    }
}

function Assert-Hash([string]$Path, [string]$Sha256, [string]$What) {
    $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash
    if ($actual -ne $Sha256.ToUpperInvariant()) {
        throw "$What has SHA-256 $actual, expected $($Sha256.ToUpperInvariant()). Nothing was installed."
    }
}

$failed = 0
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
Add-Type -AssemblyName System.IO.Compression.FileSystem

foreach ($c in $wanted) {
    $folder = if ($c.folder) { Join-Path $Destination $c.folder } else { $Destination }
    $todo = @($c.files | Where-Object { Get-Problem (Join-Path $folder $_.name) $_.sha256 $c.signer })
    if ($todo.Count -eq 0) {
        Write-Host "OK       $($c.label) in $folder"
        continue
    }
    if ($List) {
        # Licence files don't count as missing here: only the files the layer loads.
        $todo = @($todo | Where-Object { $c.check -contains $_.name })
        if ($todo.Count -eq 0) { Write-Host "OK       $($c.label) in $folder"; continue }
        foreach ($f in $todo) {
            Write-Host ("NEEDED   {0}: {1} ({2})" -f $c.label, $f.name, (Get-Problem (Join-Path $folder $f.name) $f.sha256 $c.signer))
        }
        continue
    }
    if (-not $PSCmdlet.ShouldProcess($folder, "Download $($c.label)")) { continue }
    Write-Host "Getting  $($c.label) ..."
    $stage = Join-Path ([IO.Path]::GetTempPath()) ('pl-runtimes-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $stage | Out-Null
    try {
        if ($c.archive) {
            $zip = Join-Path $stage 'download.zip'
            Save-Url $c.archive $zip
            Assert-Hash $zip $c.archiveSha256 "The download of $($c.label)"
            $unpacked = Join-Path $stage 'unpacked'
            [IO.Compression.ZipFile]::ExtractToDirectory($zip, $unpacked)
        }
        foreach ($f in $todo) {
            $source = if ($f.source) { $f.source } else { $f.name }
            $staged = Join-Path $stage ([IO.Path]::GetFileName($f.name))
            if ($c.archive) {
                $inside = Join-Path $unpacked ($source -replace '/', '\')
                if (-not (Test-Path -LiteralPath $inside)) {
                    # Some archives keep everything in one top folder.
                    $inside = Get-ChildItem -LiteralPath $unpacked -Recurse -File |
                        Where-Object { $_.FullName.Replace('\', '/').EndsWith('/' + $source) } |
                        Select-Object -First 1 -ExpandProperty FullName
                }
                if (-not $inside) { throw "$source is not in the $($c.label) download." }
                Copy-Item -LiteralPath $inside -Destination $staged
            } else {
                Save-Url ("{0}/{1}" -f $c.base.TrimEnd('/'), $source) $staged
            }
            Assert-Hash $staged $f.sha256 "$($f.name) from $($c.label)"
        }
        foreach ($f in $todo) {
            $target = Join-Path $folder $f.name
            New-Item -ItemType Directory -Force -Path (Split-Path -Parent $target) | Out-Null
            if (Test-Path -LiteralPath $target) {
                $old = '{0}.old-{1:yyyyMMdd-HHmmss}' -f $target, (Get-Date)
                Move-Item -LiteralPath $target -Destination $old
                Write-Host "         kept the previous $($f.name) as $(Split-Path -Leaf $old)"
            }
            Move-Item -LiteralPath (Join-Path $stage ([IO.Path]::GetFileName($f.name))) -Destination $target
        }
        $left = @($c.files | Where-Object { Get-Problem (Join-Path $folder $_.name) $_.sha256 $c.signer })
        if ($left.Count) { throw "after installing, these still fail their check: $($left.name -join ', ')" }
        Write-Host "OK       $($c.label) in $folder"
    } catch {
        $failed++
        Write-Host "FAILED   $($c.label): $($_.Exception.Message)" -ForegroundColor Red
    } finally {
        Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue
    }
}

if ($failed) {
    Write-Host "$failed component(s) failed." -ForegroundColor Red
    exit 1
}
if (-not $List) { Write-Host 'Done. Run "Check install files" in the launcher to confirm.' }
