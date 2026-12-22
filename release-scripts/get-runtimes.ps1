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
Any of D3D12, DLSS, DLSSRR, Streamline, MFG, FSR, XeSS, SDL3, FrameWarp. Default: all of them
but FrameWarp.
DLSS5 (experimental, opt-in, never part of the default) gets everything DLSS 5 needs into
dlss5\ beside the exe: NVIDIA's DLSS 310.9.16, ReShade with add-on support and RenoDX's DLSS 5
add-on (in dlss5\reshade\), and the neural-rendering model for this PC's card. The normal
dlss\ and streamline\ folders are not touched.

.PARAMETER Dlss5Dir
Where the DLSS 5 files go, when the layer keeps them somewhere other than dlss5\ beside its exe
(the DLSS 5 / ReShade folder on Vice Deck's layer form). ReShade goes in its reshade\ folder.

.PARAMETER Into
Put every component asked for straight into this folder instead of its usual folder beside the
exe (a folder chosen on the layer's Files tab in Vice Deck). -Destination isn't needed then.

.PARAMETER Libraries
Vice Deck's libraries folder: each component goes in <library>\<version>\ there, for every layer
to share. -Destination isn't needed then.

.PARAMETER Gpu
Which DLSS 5 model to get: Auto (default: from this PC's NVIDIA card), RTX50 (NVIDIA's signed
310.9.16 build) or RTX20-40 (ShortFuse's patched 310.8.SF-v2 build).

.PARAMETER From
A folder with files you already downloaded (the release zips, the ReShade setup exe, or the
files themselves). Anything found there by name is used instead of downloading it, and checked
the same way.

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
    [ValidateSet('Auto', 'RTX50', 'RTX20-40')]
    [string]$Gpu = 'Auto',
    [string]$From,
    [string]$Dlss5Dir,
    [string]$Into,
    [string]$Libraries,
    [switch]$List
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$manifest = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'runtimes.json') -Raw | ConvertFrom-Json
$known = @{}
foreach ($c in $manifest.components) { $known[$c.id.ToLowerInvariant()] = $c }

$fixed = if ($Libraries) { $Libraries } else { $Into }
if ($fixed) {
    # Nothing goes beside a layer's exe: no layer folder is needed.
    $fixed = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($fixed)
    if ($Libraries) { $Libraries = $fixed } else { $Into = $fixed }
    if (-not $List) { New-Item -ItemType Directory -Force -Path $fixed | Out-Null }
    if (-not $Destination) { $Destination = $fixed }
}
if (-not $Destination) {
    $Destination = (Read-Host 'Folder holding vodka.exe or larp.exe').Trim().Trim('"')
}
$Destination = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Destination)
if (-not $fixed -and -not (Test-Path -LiteralPath $Destination -PathType Container)) {
    throw "No folder at '$Destination'."
}
if (-not $fixed -and -not (Test-Path -LiteralPath (Join-Path $Destination 'vodka.exe')) -and
    -not (Test-Path -LiteralPath (Join-Path $Destination 'larp.exe'))) {
    Write-Warning "Neither vodka.exe nor larp.exe is in '$Destination'. The files are put there anyway."
}

function Get-CardTier {
    # The DLSS 5 model to use on this PC: RTX50, RTX20-40, or nothing for other cards.
    $names = @(Get-CimInstance Win32_VideoController -ErrorAction SilentlyContinue | ForEach-Object { $_.Name })
    foreach ($n in $names) { if ($n -match 'RTX\s*50\d\d') { return @('RTX50', $n) } }
    foreach ($n in $names) { if ($n -match 'RTX\s*[234]0\d\d|RTX\s*A?\d{4}\s*Ada') { return @('RTX20-40', $n) } }
    return @($null, ($names -join ', '))
}

$names = @($Components | ForEach-Object { $_ -split ',' } | Where-Object { $_ } | ForEach-Object { $_.Trim() })
$wanted = foreach ($name in $names) {
    $group = $manifest.groups.PSObject.Properties | Where-Object { $_.Name -eq $name } | Select-Object -First 1
    if ($group) {
        $tier = $Gpu
        if ($tier -eq 'Auto') {
            $found = Get-CardTier
            if (-not $found[0]) {
                throw "DLSS 5 needs an NVIDIA RTX card; this PC has: $($found[1]). Use -Gpu RTX50 or -Gpu RTX20-40 to get a model anyway."
            }
            $tier = $found[0]
            Write-Host "Card     $($found[1]): the $tier DLSS 5 model"
        }
        $ids = @($group.Value.components) + @($group.Value.byGpu.$tier)
        foreach ($id in $ids) { $known[$id.ToLowerInvariant()] }
        continue
    }
    $c = $known[$name.ToLowerInvariant()]
    if (-not $c) { throw "Unknown component '$name'. Known: $(($manifest.components.id + $manifest.groups.PSObject.Properties.Name) -join ', ')." }
    $c
}

function Get-Problem([string]$Path, [string]$Sha256, [string]$Signer, $Size) {
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) { return 'missing' }
    if ($Size -and (Get-Item -LiteralPath $Path).Length -ne [int64]$Size) { return "different file ($((Get-Item -LiteralPath $Path).Length) bytes)" }
    if ($Sha256) {
        # Files with no published hash are checked through their download's hash instead.
        $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash
        if ($actual -ne $Sha256.ToUpperInvariant()) { return "different file (SHA-256 $actual)" }
    }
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

function Get-Download([string]$Uri, [string]$Path) {
    # A copy in -From (by the download's own file name) is used instead of the internet.
    if ($From) {
        $local = Join-Path $From ([Uri]::UnescapeDataString(([Uri]$Uri).Segments[-1]))
        if (Test-Path -LiteralPath $local -PathType Leaf) {
            Write-Host "         using $local"
            Copy-Item -LiteralPath $local -Destination $Path
            return
        }
    }
    Save-Url $Uri $Path
}

function Expand-Download([string]$Path, [string]$Kind, [string]$To) {
    if ($Kind -eq 'appendedZip') {
        # An installer exe with a zip at its end (ReShade's setup): find the zip's end record,
        # work out where the zip starts, and keep only that part.
        $bytes = [IO.File]::ReadAllBytes($Path)
        $eocd = -1
        for ($i = $bytes.Length - 22; $i -ge [Math]::Max(0, $bytes.Length - 65557); $i--) {
            if ($bytes[$i] -eq 0x50 -and $bytes[$i + 1] -eq 0x4B -and $bytes[$i + 2] -eq 5 -and $bytes[$i + 3] -eq 6) { $eocd = $i; break }
        }
        if ($eocd -lt 0) { throw 'the download holds no zip archive.' }
        $cdSize = [BitConverter]::ToUInt32($bytes, $eocd + 12)
        $cdOffset = [BitConverter]::ToUInt32($bytes, $eocd + 16)
        $start = $eocd - $cdSize - $cdOffset
        if ($start -lt 0) { throw 'the zip archive in the download is damaged.' }
        $zip = "$Path.zip"
        $out = [IO.File]::Create($zip)
        try { $out.Write($bytes, [int]$start, $bytes.Length - [int]$start) } finally { $out.Dispose() }
        $Path = $zip
    }
    [IO.Compression.ZipFile]::ExtractToDirectory($Path, $To)
}

function Assert-Hash([string]$Path, [string]$Sha256, [string]$What) {
    if (-not $Sha256) {
        Write-Host "         $What has no published checksum; not checked." -ForegroundColor Yellow
        return
    }
    $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash
    if ($actual -ne $Sha256.ToUpperInvariant()) {
        throw "$What has SHA-256 $actual, expected $($Sha256.ToUpperInvariant()). Nothing was installed."
    }
}

$failed = 0
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
Add-Type -AssemblyName System.IO.Compression.FileSystem

foreach ($c in $wanted) {
    $sub = if ($c.folder) { $c.folder -replace '^dlss5\\?', '' } else { '' }
    if ($Libraries -and -not $c.library) { throw "$($c.id) isn't one of the shared libraries." }
    $folder = if ($Libraries) { Join-Path (Join-Path $Libraries $c.library) $c.version }
              elseif ($Into) { $Into }
              elseif ($Dlss5Dir -and $c.folder -match '^dlss5(\\|$)') { if ($sub) { Join-Path $Dlss5Dir $sub } else { $Dlss5Dir } }
              elseif ($c.folder) { Join-Path $Destination $c.folder } else { $Destination }
    $todo = @($c.files | Where-Object { Get-Problem (Join-Path $folder $_.name) $_.sha256 $c.signer $_.size })
    if ($todo.Count -eq 0) {
        Write-Host "OK       $($c.label) in $folder"
        continue
    }
    if ($List) {
        # Licence files don't count as missing here: only the files the layer loads.
        $todo = @($todo | Where-Object { $c.check -contains $_.name })
        if ($todo.Count -eq 0) { Write-Host "OK       $($c.label) in $folder"; continue }
        foreach ($f in $todo) {
            Write-Host ("NEEDED   {0}: {1} ({2})" -f $c.label, $f.name, (Get-Problem (Join-Path $folder $f.name) $f.sha256 $c.signer $f.size))
        }
        continue
    }
    if (-not $c.archive -and -not $c.base) {
        $failed++
        Write-Host "FAILED   $($c.label): there is no download for it. Add the file in Vice Deck (Tools, Shared libraries)." -ForegroundColor Red
        continue
    }
    if (-not $PSCmdlet.ShouldProcess($folder, "Download $($c.label)")) { continue }
    Write-Host "Getting  $($c.label) ..."
    $stage = Join-Path ([IO.Path]::GetTempPath()) ('pl-runtimes-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $stage | Out-Null
    try {
        if ($c.archive) {
            $zip = Join-Path $stage 'download.bin'
            Get-Download $c.archive $zip
            Assert-Hash $zip $c.archiveSha256 "The download of $($c.label)"
            $unpacked = Join-Path $stage 'unpacked'
            Expand-Download $zip $c.archiveKind $unpacked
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
                Get-Download ("{0}/{1}" -f $c.base.TrimEnd('/'), $source) $staged
            }
            if ($f.sha256) { Assert-Hash $staged $f.sha256 "$($f.name) from $($c.label)" }
            $problem = Get-Problem $staged $f.sha256 $c.signer $f.size
            if ($problem) { throw "$($f.name) from $($c.label): $problem. Nothing was installed." }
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
        $left = @($c.files | Where-Object { Get-Problem (Join-Path $folder $_.name) $_.sha256 $c.signer $_.size })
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
