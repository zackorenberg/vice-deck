<#
 larp save manager for 7952987A (keeps every save, swaps them into the game's slots).
 Usage (or double-click save-manager.cmd for the menu):
   saves.ps1                         menu
   saves.ps1 list                    the slots as the game sees them, and the library
   saves.ps1 archive [-Quiet]        copy every slot's current save into the library (new ones only)
   saves.ps1 restore -Id <n|folder>  put a library save back into the slot it was made in
   saves.ps1 restore -Id <n> -ToSlot <k>   EXPERIMENTAL: into another slot (rewrites the slot name)
   saves.ps1 backup                  zip the whole saves folder into backups\
 Never runs while larp.exe runs. Every restore archives all slots and zips the saves folder first.
 Format (larp's XGameSave, crates/larp-hle/src/modules/xgamesave.rs): saves\<user>\<scid>\
 <name>~<fnv1a64(name)>\v<N>\{0,1,manifest}; the highest complete v<N> is the slot's save.
#>
param(
  [Parameter(Position = 0)][ValidateSet('menu', 'list', 'archive', 'restore', 'backup')][string]$Command = 'menu',
  [string]$Id,
  [int]$ToSlot = -1,
  [switch]$Quiet
)
$ErrorActionPreference = 'Stop'
$Here = Split-Path -Parent $MyInvocation.MyCommand.Path
$Library = Join-Path $Here 'library'
$Backups = Join-Path $Here 'backups'
$KeepBackups = 60
$TitleId = '7952987A'
if ($env:LARP_DATA_DIR) { $DataDir = $env:LARP_DATA_DIR.Trim().Trim('"') } else { $DataDir = Join-Path $env:LOCALAPPDATA 'larp\data' }
$SavesRoot = Join-Path $DataDir "$TitleId\saves"

Add-Type -TypeDefinition @"
public static class LarpSaveFnv {
  public static ulong Hash(string s) {
    ulong h = 0xcbf29ce484222325UL;
    foreach (byte b in System.Text.Encoding.UTF8.GetBytes(s)) { unchecked { h = (h ^ b) * 0x100000001b3UL; } }
    return h;
  }
}
"@

function Say($text) { if (-not $Quiet) { Write-Host $text } }

function Assert-GameClosed {
  if (Get-Process -Name larp -ErrorAction SilentlyContinue) {
    throw 'larp.exe is running. Close the game first: it keeps the save slots open.'
  }
}

function Read-Manifest([string]$path) {
  $b = [IO.File]::ReadAllBytes($path); $out = @(); $i = 0
  while ($i + 4 -le $b.Length) {
    $n = [BitConverter]::ToUInt32($b, $i); $i += 4
    if ($i + $n -gt $b.Length) { return $null }
    $out += [Text.Encoding]::UTF8.GetString($b, $i, $n); $i += $n
  }
  if ($out.Count -lt 2) { return $null }
  return , $out
}

function Write-Manifest([string]$path, [string[]]$strings) {
  $ms = New-Object IO.MemoryStream
  foreach ($s in $strings) {
    $sb = [Text.Encoding]::UTF8.GetBytes($s)
    $ms.Write([BitConverter]::GetBytes([uint32]$sb.Length), 0, 4); $ms.Write($sb, 0, $sb.Length)
  }
  [IO.File]::WriteAllBytes($path, $ms.ToArray())
}

# The highest complete committed version of a container folder (as larp picks it).
function Get-CurrentVersion([string]$containerDir) {
  $versions = Get-ChildItem -LiteralPath $containerDir -Directory | Where-Object { $_.Name -match '^v[1-9][0-9]*$' } |
    Sort-Object { [uint64]$_.Name.Substring(1) } -Descending
  foreach ($v in $versions) {
    $m = Join-Path $v.FullName 'manifest'
    if (-not (Test-Path -LiteralPath $m)) { continue }
    $names = Read-Manifest $m
    if ($null -eq $names) { continue }
    $blobs = $names.Count - 2; $ok = $true
    for ($i = 0; $i -lt $blobs; $i++) { if (-not (Test-Path -LiteralPath (Join-Path $v.FullName "$i") -PathType Leaf)) { $ok = $false } }
    if ($ok) { return [pscustomobject]@{ Dir = $v.FullName; Number = [uint64]$v.Name.Substring(1); Name = $names[0]; Display = $names[1]; Blobs = $(if ($names.Count -gt 2) { $names[2..($names.Count - 1)] } else { @() }) } }
  }
  return $null
}

function Get-HighestVersionNumber([string]$containerDir) {
  $max = [uint64]0
  if (Test-Path -LiteralPath $containerDir) {
    foreach ($e in Get-ChildItem -LiteralPath $containerDir) {
      if ($e.Name -match '^v([1-9][0-9]*)(\.new)?$') { $n = [uint64]$Matches[1]; if ($n -gt $max) { $max = $n } }
    }
  }
  return $max
}

# What the save's data blob (file 0) says about itself: its 0x180-byte header is plain.
function Read-SaveInfo([string]$blob0) {
  $fs = [IO.File]::OpenRead($blob0)
  try { $h = New-Object byte[] 0x180; $got = $fs.Read($h, 0, 0x180); $len = $fs.Length } finally { $fs.Close() }
  if ($got -lt 0x180 -or [Text.Encoding]::ASCII.GetString($h, 0, 4) -ne 'ASAV') { return $null }
  $title = [Text.Encoding]::Unicode.GetString($h, 0x28, 0x100).Split([char]0)[0]
  $slotName = [Text.Encoding]::ASCII.GetString($h, 0x128, 0x20).Split([char]0)[0]
  $pct = [BitConverter]::ToSingle($h, 0x158)
  if ([single]::IsNaN($pct) -or $pct -lt 0 -or $pct -gt 100) { $pct = $null }
  $secs = [BitConverter]::ToInt64($h, 0x20)
  $saved = $null
  if ($secs -gt 0 -and $secs -lt 4102444800) { $saved = [DateTimeOffset]::FromUnixTimeSeconds($secs).LocalDateTime }
  $mission = $title -replace '^\((Autosave|Quicksave|Checkpoint)\)\s*', ''
  return [pscustomobject]@{ Title = $title; Mission = $mission; Auto = ($title -match '^\(Autosave\)');
    SlotName = $slotName; SlotIndex = [BitConverter]::ToUInt32($h, 0x15c); Percent = $pct; Saved = $saved; Bytes = $len }
}

function Get-Slots {
  if (-not (Test-Path -LiteralPath $SavesRoot)) { throw "No saves folder at $SavesRoot" }
  $slots = @()
  foreach ($c in Get-ChildItem -LiteralPath $SavesRoot -Directory -Recurse -Depth 2 | Where-Object { $_.Name -match '^SARC\d{4}~[0-9a-f]{16}$' }) {
    $v = Get-CurrentVersion $c.FullName
    if ($null -eq $v) { continue }
    $info = Read-SaveInfo (Join-Path $v.Dir '0')
    $hash = (Get-FileHash -LiteralPath (Join-Path $v.Dir '0') -Algorithm SHA256).Hash.ToLower()
    $slots += [pscustomobject]@{ Name = $v.Name; Slot = [int]$v.Name.Substring(4); ContainerDir = $c.FullName; Provider = $c.Parent.FullName; Version = $v; Info = $info; Hash = $hash }
  }
  return $slots | Sort-Object Slot
}

function Get-Provider {
  $sarc = Get-ChildItem -LiteralPath $SavesRoot -Directory -Recurse -Depth 2 | Where-Object { $_.Name -match '^SARC\d{4}~' } | Select-Object -First 1
  if ($sarc) { return $sarc.Parent.FullName }
  $player = Get-ChildItem -LiteralPath $SavesRoot -Directory -Recurse -Depth 2 | Where-Object { $_.Name -match '^Player~' } | Select-Object -First 1
  if ($player) { return $player.Parent.FullName }
  throw "No save provider folder under ${SavesRoot}: start the game once and save."
}

function Get-LibraryEntries {
  if (-not (Test-Path -LiteralPath $Library)) { return @() }
  $all = foreach ($d in Get-ChildItem -LiteralPath $Library -Directory) {
    $j = Join-Path $d.FullName 'info.json'
    if (-not (Test-Path -LiteralPath $j)) { continue }
    $i = Get-Content -LiteralPath $j -Raw | ConvertFrom-Json
    $i | Add-Member -NotePropertyName Dir -NotePropertyValue $d.FullName -Force
    $i
  }
  return @($all | Sort-Object { [datetime]$_.saved } -Descending)
}

function Format-Pct($p) { if ($null -eq $p) { return '   ?  ' } return ('{0,5:N1}%' -f [double]$p) }

function Invoke-Archive {
  Assert-GameClosed
  New-Item -ItemType Directory -Force -Path $Library | Out-Null
  $known = @{}; foreach ($e in Get-LibraryEntries) { $known[$e.hash] = $true }
  $added = 0
  foreach ($s in Get-Slots) {
    if ($known.ContainsKey($s.Hash)) { continue }
    $when = Get-Date; if ($s.Info -and $s.Info.Saved) { $when = $s.Info.Saved }
    $dest = Join-Path $Library ('{0:yyyyMMdd-HHmmss}_{1}_{2}' -f $when, $s.Name, $s.Hash.Substring(0, 10))
    New-Item -ItemType Directory -Force -Path $dest | Out-Null
    $n = $s.Version.Blobs.Count
    for ($i = 0; $i -lt $n; $i++) { Copy-Item -LiteralPath (Join-Path $s.Version.Dir "$i") -Destination (Join-Path $dest "$i") }
    Copy-Item -LiteralPath (Join-Path $s.Version.Dir 'manifest') -Destination (Join-Path $dest 'manifest')
    [ordered]@{ slot = $s.Name; title = $s.Info.Title; mission = $s.Info.Mission; autosave = $s.Info.Auto;
      percent = $s.Info.Percent; saved = $(if ($s.Info.Saved) { $s.Info.Saved.ToString('s') } else { $when.ToString('s') });
      archived = (Get-Date).ToString('s'); hash = $s.Hash; blobs = $s.Version.Blobs } |
      ConvertTo-Json | Set-Content -LiteralPath (Join-Path $dest 'info.json') -Encoding UTF8
    $known[$s.Hash] = $true; $added++
    Say ('  archived {0}  {1}  {2}' -f $s.Name, (Format-Pct $s.Info.Percent), $s.Info.Title)
  }
  Say ("Library: {0} new, {1} in all ({2})" -f $added, (Get-LibraryEntries).Count, $Library)
}

function Invoke-Backup {
  Assert-GameClosed
  New-Item -ItemType Directory -Force -Path $Backups | Out-Null
  $zip = Join-Path $Backups ('saves-{0:yyyyMMdd-HHmmss}.zip' -f (Get-Date))
  Compress-Archive -LiteralPath $SavesRoot -DestinationPath $zip -CompressionLevel Optimal
  $old = Get-ChildItem -LiteralPath $Backups -Filter 'saves-*.zip' | Sort-Object Name -Descending | Select-Object -Skip $KeepBackups
  foreach ($o in $old) { Remove-Item -LiteralPath $o.FullName }
  Say "Backup: $zip"
}

function Resolve-Entry([string]$id) {
  $entries = Get-LibraryEntries
  if ($id -match '^\d+$' -and [int]$id -ge 1 -and [int]$id -le $entries.Count) { return $entries[[int]$id - 1] }
  $m = @($entries | Where-Object { (Split-Path -Leaf $_.Dir) -like "*$id*" })
  if ($m.Count -eq 1) { return $m[0] }
  throw "No single library save matches '$id' (use the number from the list)."
}

function Invoke-Restore([string]$id, [int]$toSlot) {
  Assert-GameClosed
  if (-not $id) { throw 'restore needs -Id (the number from the list)' }
  $e = Resolve-Entry $id
  $target = $e.slot
  $cross = $false
  if ($toSlot -ge 0) { $target = 'SARC{0:D4}' -f $toSlot; $cross = ($target -ne $e.slot) }
  Say "Before restoring: archiving every slot and zipping the saves folder ..."
  Invoke-Archive; Invoke-Backup
  $provider = Get-Provider
  $existing = Get-Slots | Where-Object { $_.Name -eq $target } | Select-Object -First 1
  if ($existing) { $cdir = $existing.ContainerDir } else { $cdir = Join-Path $provider ('{0}~{1:x16}' -f $target, [LarpSaveFnv]::Hash($target)) }
  New-Item -ItemType Directory -Force -Path $cdir | Out-Null
  $n = (Get-HighestVersionNumber $cdir) + 1
  $staged = Join-Path $cdir "v$n.new"
  if (Test-Path -LiteralPath $staged) { throw "A half-written $staged is in the way: start the game once (larp clears it) and retry." }
  New-Item -ItemType Directory -Path $staged | Out-Null
  $blobs = @($e.blobs)
  for ($i = 0; $i -lt $blobs.Count; $i++) { Copy-Item -LiteralPath (Join-Path $e.Dir "$i") -Destination (Join-Path $staged "$i") }
  if ($cross) {
    # The data blob's plain header names its slot (0x128, 32 bytes ASCII) and its index (0x15c, u32).
    $p = Join-Path $staged '0'; $b = [IO.File]::ReadAllBytes($p)
    for ($k = 0; $k -lt 0x20; $k++) { $b[0x128 + $k] = 0 }
    $nb = [Text.Encoding]::ASCII.GetBytes($target); [Array]::Copy($nb, 0, $b, 0x128, $nb.Length)
    [Array]::Copy([BitConverter]::GetBytes([uint32]$toSlot), 0, $b, 0x15c, 4)
    [IO.File]::WriteAllBytes($p, $b)
    Write-Manifest (Join-Path $staged 'manifest') (@($target, $target) + $blobs)
  } else {
    Copy-Item -LiteralPath (Join-Path $e.Dir 'manifest') -Destination (Join-Path $staged 'manifest')
  }
  Rename-Item -LiteralPath $staged -NewName "v$n"
  Say ('Restored into {0} (version v{1}): {2} {3}' -f $target, $n, (Format-Pct $e.percent), $e.title)
  if ($cross) { Say 'EXPERIMENTAL cross-slot restore: if the game shows the slot as corrupt, restore the newest zip in backups\.' }
}

function Show-List {
  $slots = @(Get-Slots); $entries = @(Get-LibraryEntries)
  $inSlot = @{}; foreach ($s in $slots) { $inSlot[$s.Hash] = $s.Name }
  Write-Host ''
  Write-Host "GAME SLOTS  ($SavesRoot)"
  foreach ($s in $slots) {
    $when = ''; if ($s.Info.Saved) { $when = $s.Info.Saved.ToString('yyyy-MM-dd HH:mm') }
    Write-Host ('  {0}  {1}  {2,-16}  {3}' -f $s.Name, (Format-Pct $s.Info.Percent), $when, $s.Info.Title)
  }
  Write-Host ''
  Write-Host "LIBRARY  ($($entries.Count) saves, newest first)"
  $i = 0
  foreach ($e in $entries) {
    $i++
    $mark = ''; if ($inSlot.ContainsKey($e.hash)) { $mark = "  [in $($inSlot[$e.hash])]" }
    Write-Host ('  {0,3}. {1}  {2}  {3:yyyy-MM-dd HH:mm}  {4}{5}' -f $i, $e.slot, (Format-Pct $e.percent), [datetime]$e.saved, $e.title, $mark)
  }
  Write-Host ''
}

function Show-Menu {
  while ($true) {
    try { Show-List } catch { Write-Host $_.Exception.Message -ForegroundColor Red }
    Write-Host '[A] archive slots now   [R] restore a library save into its slot   [X] restore into another slot (experimental)'
    Write-Host '[B] zip a backup now    [O] open the library folder                [Q] quit'
    $c = (Read-Host 'Choice').Trim().ToUpper()
    try {
      switch ($c) {
        'A' { Invoke-Archive }
        'R' { Invoke-Restore (Read-Host 'Library number') -1 }
        'X' { $id = Read-Host 'Library number'; $k = [int](Read-Host 'Target slot number (e.g. 3 for SARC0003)'); Invoke-Restore $id $k }
        'B' { Invoke-Backup }
        'O' { New-Item -ItemType Directory -Force -Path $Library | Out-Null; Invoke-Item $Library }
        'Q' { return }
        default { }
      }
    } catch { Write-Host $_.Exception.Message -ForegroundColor Red }
    if ($c -ne 'Q') { Read-Host 'Enter to continue' | Out-Null }
  }
}

try {
  switch ($Command) {
    'menu' { Show-Menu }
    'list' { Show-List }
    'archive' { Invoke-Archive }
    'backup' { Invoke-Backup }
    'restore' { Invoke-Restore $Id $ToSlot }
  }
} catch {
  Write-Host $_.Exception.Message -ForegroundColor Red
  exit 1
}
