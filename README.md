# Playthrough Launcher

A Windows launcher for the larp-family compatibility layers (larp and VODKA). It keeps
**players** apart, each with their own saves, settings and history:

- **Settings:** settings profiles, with per-player overrides on top.
- **Backups:** every time the game closes, the saves are zipped and new saves are archived.
- **Archive:** sorted by chapter.
- **Sync (optional):** shares a player's saves with another PC through a shared folder.

Spec: v0.1 draft, 2026-12-12. Folder sync follows the sync plan agreed on the same day.

The launcher never connects to the internet. It has no updater, no telemetry and no downloads.
For sync, Dropbox, Google Drive or a mapped drive moves the files.

---

## Contents

1. [Running it](#running-it)
2. [Where files go](#where-files-go)
3. [First setup](#first-setup)
4. [Players](#players)
5. [Playing](#playing)
6. [After the game closes](#after-the-game-closes)
7. [Settings profiles and overrides](#settings-profiles-and-overrides)
8. [The archive](#the-archive)
9. [Installs](#installs)
10. [Options and paths](#options-and-paths)
11. [Tools](#tools)
12. [PC checks](#pc-checks)
13. [Install files and download scripts](#install-files-and-download-scripts)
14. [Launch options](#launch-options)
15. [Mods](#mods)
15a. [DLSS 5](#dlss-5)
16. [Troubleshooting](#troubleshooting)
17. [Sync between PCs](#sync-between-pcs)
18. [Testing sync on a second PC](#testing-sync-on-a-second-pc)
19. [Making a release](#making-a-release)
20. [Building from source](#building-from-source)
21. [Code layout](#code-layout)
22. [Safety rules the launcher follows](#safety-rules-the-launcher-follows)
23. [Not built yet](#not-built-yet)

---

## Running it

Run `playthrough-launcher.exe`. It's one file of about 9 MB. It needs the Microsoft Edge
WebView2 runtime, which Windows 10 and 11 already have.

**Portable mode:** with a file named `portable.flag` beside the exe, everything the launcher
writes goes in that folder: config, profiles, players, logs. Paths inside that folder are
stored relative, so you can move the folder or copy it to another drive.

Without `portable.flag`, everything goes to `%APPDATA%\playthrough-launcher`.

Release packages from `scripts\make-release.ps1` include `portable.flag`.

## Where files go

Inside the launcher's data folder (the exe's folder in portable mode):

| Path | What it holds |
| --- | --- |
| `config.json` | Installs, paths, the default install and profile, the sync folder, this PC's name |
| `layer_kinds.json` | How to run each kind of layer (arguments, preload, progress patterns). Written on first start. You can edit it. |
| `chapters.json` | The chapter list used to sort the archive. Written on first start. You can edit it. |
| `errors.json` | The troubleshooting database. Written on first start. You can edit it. |
| `profiles\<id>.json` | Settings profiles |
| `schemas\<install>.json` | Each install's settings descriptions, read from its own `settings.ini` comments |
| `players\<id>\` | One folder per player (below) |
| `logs\launcher.log`, `logs\sync.log` | The launcher's own log, and the sync log |
| `_to_delete\` | Anything the launcher "deletes" is moved here. Empty it yourself. |

A player's folder `players\<id>\`:

| Path | What it holds |
| --- | --- |
| `player.json` | Name, colour, profile, overrides, install, console, locked flag, notes, pins, sync id |
| `data\` | The layer's data folder for this player (`LARP_DATA_DIR`). The game's saves are in `data\7952987A\saves`. |
| `data\7952987A\settings.ini` | Written by the launcher before every launch |
| `data\bindings.ini` | Keyboard and mouse bindings. A new player gets a copy of the most recently changed one. |
| `library\` | The archive: one folder per distinct save, in the same format as `save-manager\saves.ps1` |
| `backups\saves-<time>.zip` | A zip of the whole saves folder after every session |
| `logs\` | One log per run |
| `history.jsonl` | One line per session: time, install, exit code, length, backup, saves archived |
| `sync.json`, `sync-out\` | Sync state for this PC (only for synced players) |

## First setup

1. **Installs → Detect from a folder…** Pick a layer's folder (the repo, its `portable` folder,
   `target\release`, or an unzipped release) and the form fills in. See [Installs](#installs).
   **Find installs next to the launcher** does the same for every `larp*` / `vodka*` folder up to
   three levels above the launcher.
2. **Paths & import.** Set the game folder (the one with `game_scarlett_master.exe`), and the
   save-manager folder if you want to import its library.
3. **Players → +.** Name the player. In **Paths & import**:
   - **larp's default folder** copies your current saves into the player.
   - **Import library** copies `save-manager\library` into the player's archive.
4. **Settings → + From a settings.ini…** turns an existing `settings.ini` into a profile.
   **Read schema from a settings.ini…** gives each install its key names, descriptions and
   allowed values.

## Players

A player is one playthrough: its own saves, archive, backups, bindings and settings
overrides. The cards on **Play** show:

- the completion % and chapter of the latest save;
- the latest mission;
- when the player last played;
- the sync state, for synced players.

Click a card to select that player. Under the cards, the player's **Play panel** has the
choices that matter before a run, each saved for that player as soon as it changes:

- **Install**, **Profile** and **Console**;
- **Mods** (the install's folder, the player's own folder then the install's, or none), with
  **Manage…** for the mod list;
- **DLSS 5 (experimental)**: on, off or the install's choice, with **Set up…** for its files.
  It says when the files aren't set up;
- **Launch options**, folded underneath: resolution, DLSS preset and the rest.

Then **Back up now**, **Preload** and **▶ Play**. The same choices are also in the player's ⋯
dialog.

The card's buttons:

- **Saves:** live slots, every archived save, and backups (see [The archive](#the-archive)).
- **Settings:** this player's overrides.
- **⋯:** edit the player.
  - **Name** and **Colour**.
  - **Install:** which install this player uses. The default is the one chosen at the top of
    the Play screen.
  - **Console:** Series X or Series S, or the install's own setting.
  - **Locked:** restores then need the player's name typed.
  - **Save manager:** also copy this player's archived saves into the save manager's `library`
    folder (the Save-manager folder under Paths). Saves it already has (same hash) are skipped,
    and nothing already there is changed. Ticking it copies everything missing straight away;
    after that, new saves are copied at the end of each session.
  - **Sync**, when a sync folder is set.
  - **Delete:** moves the whole player folder to `_to_delete`. You type the name to confirm.

The panel under the cards has the selected player's profile, **Back up now**, **Preload**
and **▶ Play**, plus any warnings, such as no install or the game exe not being found.

## Playing

**▶ Play as <name>** does the following, in order:

1. Refuses if a layer is already running, whether or not the launcher started it, or if a save
   operation is in progress.
2. For a synced player, checks the sync folder and takes the lock. See
   [Sync between PCs](#sync-between-pcs).
3. Writes `settings.ini` from the profile plus the player's overrides. Keys you haven't set are
   left at the layer's default. A copy of what it wrote goes to `settings.launcher.ini`, so
   changes made in the game can be spotted later.
4. Builds the environment:
   - It removes every `LARP_*` and `VODKA_*` variable inherited from Windows.
   - It sets the game folder, cache, data folder (the player's), bindings and shader-replace
     paths, plus the install's extra `NAME=value` lines.
5. Starts the layer's `run` command. The **Running** screen shows the live log, a progress line
   with a rate and an estimated finish time while shaders build, and **Stop** / **Force stop**.
   Windows is kept awake during the run.

## After the game closes

For a Play session, the launcher does the following:

1. **Backs up** the whole saves folder into `backups\saves-<time>.zip`. It keeps the newest 60
   (set under Paths) plus any you pinned. Older ones move to `backups\_pruned`.
2. **Archives** every slot whose save is new. A save's identity is the SHA-256 of its data
   blob, the same as `saves.ps1`, so each distinct save is kept once.
3. **Compares settings.** If you changed settings in the game, the **Last run** panel lists each
   change. For each one you choose:
   - **Keep for this player** makes it an override.
   - **Save to profile** writes it into the profile.
   - **Discard** drops it. The next launch rewrites `settings.ini` anyway.
4. **Matches errors.** The exit code and the end of the log are checked against `errors.json`,
   and matching troubleshooting entries are shown.
5. **Syncs.** For a synced player, it sends the saves and releases the lock.
6. **Records the session.** A line goes into `history.jsonl`, and the card shows a summary.

## Settings profiles and overrides

- A **profile** is a named set of `settings.ini` values. One profile is the default, and each
  player can pick another.
- A player's **overrides** sit on top of its profile. Each key shows where its value comes
  from: an override, the profile, or the layer default. **Clear override** removes one.
- The editor reads each install's **schema** from the layer's own `settings.ini` comments:
  - label and description;
  - allowed values, shown as a list or as free entry for ranges;
  - when the change takes effect;
  - which `LARP_*` variable overrides the key.

  If that variable is set on an install, the editor marks the key as overridden by the
  environment.
- Keys the install's schema doesn't know are listed separately and are never written.
- **Duplicate**, **Rename**, **Delete** and **Make default** are on each profile.
  **+ From a settings.ini…** imports one.

## The archive

**Saves** on a card opens three views, in this order: **Live slots**, **All saves** (open
first) and **Backups**. The open view's button is coloured.

- **All saves:** every archived save, grouped by chapter.
  - **Grouping:** chapters come from the save's mission name, looked up in `chapters.json`.
    The list has every named mission of the five chapters: main story, mandatory short tasks,
    and optional or missable jobs. Case, punctuation and spacing don't count, so "Photo Shoot"
    matches "Photo/Shoot".
  - **A mission not in the list** is placed by its completion % against the player's saves
    whose chapter is known. Between two saves of the same chapter, it's shown as
    "≈ Chapter 2: …". Between chapters, it's "≈ Chapter 2 to 3". After the last known save,
    it's "≈ Chapter 3 or later". The fixed % bands are used only when the player has no
    placed save to compare with.
  - **Older lists:** a `chapters.json` from an earlier version is replaced by the new list
    on start. Missions you assigned yourself are kept, and the old file is kept as
    `chapters.v1.json.bak`.
  - **Unlisted missions:** they're shown under "Not in the chapter list", with a dropdown to
    assign each one to a chapter. The choice is saved to `chapters.json`.
  - **Autosaves:** hidden unless you tick the box.
  - **Per save:** a **Note**, a pin, and **Restore…**. Restore puts the save into its own slot or
    any other slot, rewriting the slot fields in the save. It can also copy the save to
    another player.
  - **What's live:** a save already in a slot shows which one.
- **Backups:** every backup zip, with pin and **Restore whole folder**. The current saves are
  zipped and archived first, then moved to `_to_delete`.
- **Live slots:** what is in the saves folder right now.

Restoring never overwrites a version. It adds a new `v<N>` above the highest existing one,
the way the game itself saves.

## Installs

An install is one build of a layer:

- name and kind (larp or VODKA);
- the exe;
- the cache folder, which can be shared by installs of the same kind;
- optional shader-replace, DLSS, Streamline and SDL paths;
- the default console;
- extra environment lines.

The table warns about:

- missing files;
- a cache folder inside a `.larp-root` tree, which the layer refuses;
- a VODKA source build without its shader-replace folder;
- installs that share a cache.

One install is the default. Each player can use another.

**Detect from a folder…** searches the folder you pick, four levels down, for `larp.exe` and
`vodka.exe`, and fills in every field it can for each one:

| Layout | Recognised by | Where the fields come from |
| --- | --- | --- |
| Source build | the exe in `<repo>\target\release` | `<repo>\vodka-env.cmd` / `larp-env.cmd`, then `target\shader-replace`, `target\release\streamline`, `SDL3.dll` beside the exe |
| Portable export | the exe beside `<kind>-env.cmd` or `cache\` (what `export-portable.cmd` makes), in `<repo>\portable` or copied anywhere | its own env script, then `shader-replace\`, `streamline\`, `dlss\`, `cache\`, `SDL3.dll` beside the exe |
| Release download | the exe at the top of the folder | files beside the exe |

- The env script's `set "NAME=value"` lines are read, with `%~dp0` and earlier variables
  expanded. The cache, shader-replace, DLSS, Streamline and SDL paths come from the script first.
- The console comes from `--console series-s` / `series-x` in the script.
- Other `LARP_*` / `VODKA_*` settings in the script, such as `LARP_RT` or
  `LARP_KEEP_GRAPHICS_PIPELINES`, go into **Extra environment**. Settings the launcher manages
  itself (game, data, bindings, and the path fields) are left out.
- DLSS falls back to a `dlss*` SDK folder next to the layers, for example
  `dlss-310.9.16\bin\x64`.
- A cache inside a folder holding `.larp-root` is refused by the layer, so in that case a
  `<install>-cache` folder beside it is suggested instead.
- If the script names a game folder and none is set yet, the form offers **Use it**.
- Under the form, each field says where its value came from, and anything to check is
  flagged ⚠.

Nothing is saved until you press **Save**.

## Options and paths

**Launcher options** (top of the page):

- **Show FPS and frame time while playing** (on by default): the run view shows the frame rate
  the layer reports in its log (`… fps, … ms/frame`, or the "times between presents" report).
- **Minimize while playing** (off by default): on Play the launcher minimizes and goes idle.
  The layer's output goes straight to the session log file; the launcher reads no lines, sends
  no progress and redraws nothing until the game exits. Then it comes back, says "Reading the
  session log…", and does everything it does after any session (errors, saves, settings, sync).
- **Checks before Play:** which [PC checks](#pc-checks) run when you press Play. All are on
  except the three that need administrator rights (pagefile, NVIDIA profile, GPU scheduling).
  A check that fails shows "Before you play", with its fix, **Play anyway** and **Cancel**.

**Paths:**

- **Game folder:** where `game_scarlett_master.exe` is.
- **Players folder:** `.\players` by default.
- **Backups kept per player:** 60 by default.
- **Save-manager folder:** used to import its library, and as the destination for players with
  **Save manager** ticked.
- **Theme**.
- **Import into <selected player>:**
  - **larp's default folder** or **Choose a saves folder…** copies a saves folder in. You can
    pick the `saves` folder itself, or the `7952987A`, data or portable folder that holds it. It never moves it, and follows a junction. The player's current saves are
    zipped, archived and moved to `_to_delete` first.
  - **Import library** copies `saves.ps1` library entries. Saves already present are skipped
    by hash, and `saves.ps1` keeps working on its own copy.
- **Sync between PCs:** see below.

## Tools

These run for the selected player with its install:

- **Warm / preload pipelines:**
  - VODKA watches the log and closes the layer once every queued pipeline is built.
  - larp uses its preload mode and exits by itself.
  - Progress and the estimated time left are shown while it runs.
- **Prepare shaders: Full / Balanced / Fast** (VODKA's `prepare-shaders`):
  - **Full** `--pipelines`: every shader and its pipelines. Every version knows it.
  - **Balanced** `--prepare-mode balanced`: needs a VODKA that knows the option. One that
    doesn't stops with an error, and the launcher says to use Full: it never silently falls
    back.
  - **Fast**: shaders only; pipelines are made while playing.
  - At the end: "Shader preparation finished: done / total · cached · newly translated ·
    pipelines · skipped". If the layer retired replacement shaders from the shader-replace
    folder (a pack from another version), that is counted and shown too.
- **Show active paths:** the layer's `config` command.
- **Mods…:** see [Mods](#mods).
- **Open data / cache folder**, **Open launcher logs**.
- **PC checks** and **Install files**: below.

## PC checks

Tools → **PC checks** runs each check on its own (**Run**) or all of them (**Run all**). The
facts come from one hidden PowerShell call (graphics cards, registry values, memory). Nothing
is changed unless you press a fix button.

| Check | Looks at | Fix button |
|---|---|---|
| Graphics card | the card with the most video memory; NVIDIA is OK, AMD is "experimental" | none |
| NVIDIA driver | driver 572.16 or newer (from Windows' version, e.g. 32.0.15.7216 = 572.16) | none |
| Windows pagefile *(admin)* | system managed (warns below 20 GB free on the system drive), or a fixed size of at least max(36 GB − RAM, 16 GB); off is bad | **Set to System Managed** (administrator prompt, restart) |
| NVIDIA shader cache profile *(admin)* | runs `vodka.exe nvprofile`: 0 set, 2 still at 512 MB, 3 nothing to do | **Apply NVIDIA profile** (administrator prompt) |
| GPU used by the layer | only with two or more GPUs: Windows' per-app setting for the layer's exe | **Use High performance GPU** (no admin) |
| Hardware-accelerated GPU scheduling *(admin)* | on (needed for DLSS Frame Generation) | **Turn on** (administrator prompt, restart) |
| Game files | `game_scarlett_master.exe` starts with `MZ`, `appdata0.rpf`, `data\ttdb\graphics\ttdb_graphics.ttpf` | none |
| Shader replacements | the install's shader-replace folder exists, isn't empty, and isn't a Victory pack (`.shader-pack-version`) | none |
| Controller remappers | DS4Windows, DSX, reWASD, x360ce, JoyToKey, AntiMicroX running | none |
| Overlays | RivaTuner / MSI Afterburner running | none |
| Memory and disk | RAM (16 GB or more), free space on the shader cache drive (20 GB) | none |
| Install files | the required runtime files; see below | none |

Checks marked *admin* need administrator rights to fix (and larp's profile command needs them
to check). They are off before Play by default. When you add an install, the launcher offers to
run them once.

## Install files and download scripts

Tools → **Check install files** (and the dialog after adding an install, or **Check** on the
Installs page) looks for each runtime beside the layer's exe, or in the install's own DLSS /
Streamline / SDL folder when set, and compares each file's SHA-256 with the published one:

- **✓ Verified**; **ℹ Present but another version** (fine if it works); **⚠ Incomplete**;
  **✗ Missing** for the required Agility SDK; **ℹ Not installed** for the optional ones.
- The game files and the shader-replace folder are checked here too.

The launcher downloads nothing. The release has a `scripts` folder; each `.cmd` takes the
install's folder (or asks for it), downloads from the publisher, checks the archive's and each
file's SHA-256 (and the signer for MFG-Unlocker), and never deletes: a different existing file
is renamed `<name>.old-<time>`. **Copy command** copies the exact command line for a missing
component.

| Script | Gets | Into |
|---|---|---|
| `Get-Recommended.cmd` | Agility SDK, DLSS, Streamline, SDL3 | (each below) |
| `Get-All.cmd` | everything below | |
| `Get-D3D12.cmd` | Microsoft Direct3D 12 Agility SDK 1.620.2 (required) | `D3D12\` |
| `Get-DLSS.cmd` | NVIDIA DLSS 310.9.16 and Ray Reconstruction | `dlss\` |
| `Get-Streamline.cmd` | NVIDIA Streamline 2.14.16 (Frame Generation, Reflex) | `streamline\` |
| `Get-MFG-Unlocker.cmd` | Universal MFG-Unlocker 1.7.3 | `mfg\` |
| `Get-DLSS5.cmd` | DLSS 5 (experimental, never part of Get-All): DLSS 310.9.16, ReShade add-on build, RenoDX DLSS 5 add-on, the model for your card. See [DLSS 5](#dlss-5) | `dlss5\` |
| `Get-FSR.cmd` | AMD FidelityFX SDK 2.4.0 | `fsr\` |
| `Get-XeSS.cmd` | Intel XeSS SDK 3.0.2 (VODKA) | `xess\` |
| `Get-SDL3.cmd` | SDL3 3.4.20 (controllers) | beside the exe |
| `Check-Runtimes.cmd` | downloads nothing; lists what is there and missing | |

All of them run `get-runtimes.ps1` with the list in `runtimes.json` (URLs and hashes). When
`fsr\` or `xess\` beside the exe holds the files, the launcher sets `LARP_FSR_PATH` /
`LARP_XESS_PATH` for you.

## Launch options

Named options per layer kind, from `layer_kinds.json` (`launchOptions`). Each sets an
environment variable or adds a game argument after `--`:

- VODKA: Resolution (`LARP_RESOLUTION`), Ultrawide, DLSS preset (`LARP_DLSS_PRESET`),
  MFG-Unlocker (`LARP_MFG_UNLOCKER` = `mfg\MFGUnlocker.dll` beside the layer), Ray
  tracing (`LARP_RT`), Performance overlay (`LARP_PERF_OVERLAY`), Pipeline banner, V-sync,
  Tearing, Intro movies (`-skipToIIS`), GPU crash diagnostics (`LARP_D3D12_DRED`).
- larp: the ones larp knows (Resolution, DLSS preset, MFG-Unlocker, Ray tracing, Performance overlay,
  Tearing, GPU crash diagnostics).

An install's options start at **Layer default** (nothing set). A player's start at **The
install's (…)**, showing what that is. A player's choice wins over the install's. The values
are set only for that launch: the warm-cache identity changes only if a value does.

## Mods

VODKA loads every `.dll` and `.asi` from `LARP_MODS_DIR` when set, then from `mods\` beside
`vodka.exe` (a name already loaded is skipped). larp loads its own `mods` folder.

- **Player dialog → Mods:** *the install's mods folder* (default), *this player's own folder,
  then the install's* (VODKA: the launcher sets `LARP_MODS_DIR` to `players\<id>\mods`), or
  *None* (`LARP_NO_MODS=1`).
- **Tools → Mods…:** both folders. Tick to turn a file on or off (adds or removes `.disabled`),
  **Add files…**, **Remove** (to `_to_delete`), **Open folder**. Not while a layer runs.
- **ReShade / RenoDX… (experimental):** copies `ReShade64.dll` and any `.addon64` (RenoDX) into
  the folder and starts a `ReShade.ini` there. The layer loads ReShade like any mod; whether it
  hooks Direct3D 12 in time depends on the layer. Remove it if the game doesn't start.

## DLSS 5

Experimental. DLSS 5 neural rendering through ReShade and RenoDX's DLSS 5 add-on, run on the
layer's own DLSS calls (the sources follow
[DLSS5oneclick](https://github.com/faisalkindi/DLSS5oneclick)). It lives in its own folder
and is a switch: the normal `dlss\` and `streamline\` folders are never changed.

**Get the files** with `scripts\Get-DLSS5.cmd "<folder of vodka.exe>"`. It finds your card and
puts into `dlss5\` beside the exe:

| File | Where from | Checked by |
|---|---|---|
| `dlss5\nvngx_dlss.dll`, `nvngx_dlssd.dll` | NVIDIA's DLSS repository, 310.9.16 | SHA-256 and NVIDIA signature |
| `dlss5\nvngx_dlssnr.dll`, RTX 50 | NVIDIA's signed 310.9.16 model, mirrored by RankFTW/rhi-repo (`dlssnr-310.9.16-nvidia`) | SHA-256 of the zip and the file, NVIDIA signature |
| `dlss5\nvngx_dlssnr.dll`, RTX 20/30/40 | ShortFuse's patched 310.8.SF-v2 model, rhi-repo (`dlssnr-310.8.SF-v2`) | SHA-256 of the zip, file size |
| `dlss5\reshade\renodx-dlss5.addon64` | RenoDX DLSS 5 add-on 10.8.0, rhi-repo | SHA-256 of the zip, file size |
| `dlss5\reshade\ReShade64.dll` | ReShade 6.8.0 with full add-on support, reshade.me | HTTPS only (reshade.me publishes no checksum) |

A second argument picks the model by hand: `Get-DLSS5.cmd "<folder>" RTX20-40`. With
`get-runtimes.ps1 -Components DLSS5 -From <folder>`, files you already downloaded (the release
zips, the ReShade setup exe or the files themselves) are used instead of downloading. **Tools →
DLSS 5…** shows what's there, puts files you picked in the right place, copies DLSS from the
install's normal DLSS folder, and moves the DLSS 5 folder to `_to_delete`.

**Turn it on** with the **DLSS 5** launch option: for every player in the install's options, or
for one player in their ⋯ dialog (or in Tools → DLSS 5). Off changes nothing. On, at each Play:

- `LARP_DLSS_PATH` points at `dlss5\`, so DLSS and the model come from there. Streamline
  (frame generation, Reflex) still comes from `streamline\`.
- VODKA loads ReShade from `dlss5\reshade\` through `LARP_MODS_DIR`; the install's `mods\`
  folder still loads too. Where that variable is taken (the player's own mods folder) or the
  layer has none (larp), ReShade and the add-on are copied into the mods folder the layer reads,
  recorded in `dlss5-reshade.json` there, and turned off (`.disabled`) again on runs with DLSS 5
  off. A different ReShade already there is moved to `_to_delete`, not overwritten.
- `RESHADE_DISABLE_LOADING_CHECK=1` is set: loaded under its own name by anything but its
  injector, ReShade refuses to start (the layer logs Windows error 1114).
- `RESHADE_BASE_PATH_OVERRIDE` points ReShade at the folder it was loaded from: injected,
  it would otherwise read its `ReShade.ini`, write its log and look for add-ons beside the
  layer's exe, and never find the DLSS 5 add-on.
- `dlss5\reshade\ReShade.ini` gets `[ADDON] AddonPath=.\` and `[RenoDX.DLSS5] NRRuntimePath=`
  the model in `dlss5\` (the add-on otherwise looks only beside itself and the exe), keeping any
  other settings. A
  `LoadFromDllMain` key is taken out (in ReShade 6.8 it lists add-ons by name).
- Play refuses to start while files are missing, or when the player's Mods is None, and says why.

The **DLSS 5** PC check reports the folder: not set up, incomplete, or ready, and whether the
model fits the card (the RTX 50 build does not run on RTX 20/30/40). In the game, DLSS must be the
upscaler. ReShade's overlay opens with Home; F6 turns neural rendering on and off, and the
add-on's own panel in the overlay has its Strength, Style and Look settings. The 310.9.16 model
asks for NVIDIA driver 615.00 or newer. Whether the add-on catches the layer's DLSS
calls is untested: if the game doesn't start or DLSS 5 doesn't show, turn it off.

The model and the add-on are a leaked, closed-source build passed around by the community; the
script pins exactly which files it accepts, but nobody can vouch for what's in them.

## Troubleshooting

This lists the entries in `errors.json`, with a search box:

- device removed or GPU reset;
- device hung;
- intentional abort;
- engine breakpoint;
- page file too small;
- missing breadcrumbs;
- heap warnings.

Each entry lists the codes it matches (decimal or hex), likely causes and steps to try. After a
run, entries that match the exit code or log are shown on the **Last run** panel too.

**Crash explanations.** When a run ends badly the launcher also reads the layer's own crash
record (`<data>\7952987A\crashes.log`, the record of that process since it started) and its
fault site (`module+0xoffset`). Entries can match a site: a 30-second hang watchdog, a missing
`ttdb_graphics.ttpf` or `appdata0.rpf`, a damaged `.rpf`, the DLAA-on-Series-S assertion, the
NVIDIA driver or Frame Generation, the AMD shader compiler, game code, an illegal instruction,
an Agility SDK problem, out of memory, a GPU without ray tracing. The most specific entry shows
first, and the crash record itself is shown under it. `errors.json` and `layer_kinds.json` are
replaced by newer shipped versions on start (the old file is kept as `<name>.v<N>.bak`).

---

## Sync between PCs

Sync is **optional and off** until you choose a sync folder.

**What syncs:**
- Only the **game saves** of the players you share sync.
- Each player is shared on its own.
- Settings, profiles, overrides, bindings, backups, installs and paths stay on each PC.
- The archive isn't copied, but each PC adds the saves it receives to its own archive, so both
  archives end up holding every save.

### Turning it on

1. On each PC, go to **Paths & import → Sync between PCs**:
   - Choose a folder both PCs can see, for example a folder inside Dropbox or Google Drive, or
     a mapped network drive.
   - Give **This PC's name** something you'll recognise, such as "Main PC" or "Laptop".
   - Press **Save**.
2. On the PC that has the saves, open the player's **⋯ → Share this player**. Its current
   saves are sent.
3. On the other PC, go to **Paths & import → Shared players in the sync folder**.
   - Pick **as a new player**, or **into <existing player>**, and press **Join**.
   - The saves come in on the next **Play** or **Sync now**.
   - If the existing player already has different saves, you'll be asked which side to keep.

### What happens

- **On Play:** the launcher shows "Starting <name>" for about 15 seconds while it does the
  following:
  1. Sends any saves left over from an earlier session.
  2. Checks that no other PC is playing this player.
  3. Takes the **lock**: a file in the sync folder naming this PC.
  4. Waits 15 seconds for the cloud app to copy the lock to the other PC, then checks again.
     If the other PC took the lock at the same moment, both PCs back off, and you press Play
     again on one of them.
  5. Brings in newer saves from the other PC, if there are any. Your current saves are backed
     up and archived first.
- **On exit:** the saves are sent as a new **snapshot**, and the lock is removed.
  - If no saves changed, the session is still recorded in the history.
  - If the folder can't be reached at that moment, the snapshot waits on this PC and the lock
    stays. The other PC can't start this player until the snapshot is sent, either at the next
    launch or with **Sync now**.
- **When the launcher starts:** it sends anything left from an earlier run and clears this
  PC's leftover lock, as long as no game is running.

### States shown on the card

| Badge | Meaning | Can play? |
| --- | --- | --- |
| ✓ In sync | Both sides have the same saves | Yes |
| ↓ Newer saves | The other PC has newer saves. They come in when you press Play. | Yes |
| ↑ Saves to send | This PC has saves the folder doesn't. They're sent after the next session or with Sync now. | Yes |
| ↑ Send pending | A finished session's snapshot hasn't reached the folder yet | Yes, and it's sent first |
| ↑ Lock left on this PC | The launcher closed during a session. Cleared on the next launch or with Sync now. | Yes |
| ● Playing here | This PC is running the game for this player | — |
| 🔒 Playing on <PC> | Another PC holds the lock | No |
| … Saves arriving | A snapshot is still copying into the folder | No, press Retry in a moment |
| ⚠ Conflict | Both PCs have saves the other doesn't | No, choose a side first |
| ⚠ Folder unreachable | The folder isn't there (cloud app stopped, drive not mapped) | No |

The panel under the cards also has **Sync now**, **History** and, for a conflict, a locked
player or an unreachable folder, **Details…**.

### Conflicts

A conflict can only happen after a **Force unlock**, or when a PC played while it couldn't send
its saves. The dialog shows each side slot by slot. Slots that differ are highlighted, and the
side with the furthest save gets a ★.

- **Keep <side>'s saves** keeps that side as a whole. Saves are never mixed slot by slot.
- Before anything changes, every side's saves go into this PC's archive. From there you can
  restore any save into a slot.
- **Decide later** closes the dialog. The player can't start until you choose.
- The choice is sent as a "Conflict resolved" snapshot, and the other PC picks it up.

### Locks and Force unlock

Only one PC can play a player at a time. If a PC crashed or lost its connection while holding
the lock, the other PC can use **Details… → Force unlock** after typing the player's name.
Saves the crashed PC made since its last sync turn into a conflict when it comes back.

### Sync history

**History** lists every snapshot, newest first. Each row has:

- the time and PC;
- what kind it is: Shared, Session, Sync now, or Conflict resolved;
- the session's start and end times;
- the furthest save.

The snapshot this PC's saves came from is marked "this PC's saves".

### Stopping

- **⋯ → Stop syncing** turns sync off for one player on this PC. Its saves stay, and nothing in
  the folder changes.
- **Turn sync off** under Paths turns it off for the whole PC. Shared players then can't start
  until it's back on, or until you stop syncing them.

### The sync folder

```
<sync folder>\playthrough-sync\
  format.json
  players\<sync-id>\
    player.json              the shared player's name (written once)
    lock.json                present while a PC is playing this player
    snapshots\<time>-<pc>-<random>\
      saves.zip              the saves folder
      manifest.json          written last: parents, PC, session start and end,
                             zip size and SHA-256, each slot's hash, title and %
  _to_delete\                old snapshots (beyond the newest 30) end up here
```

- **Nothing is overwritten.** Snapshots are only ever added.
- **Incomplete copies are ignored.** A snapshot counts only once its manifest is there and the
  zip's size and SHA-256 match it. One that is still uploading or downloading is ignored. After
  an hour it's treated as abandoned.
- **Order comes from history.** Each snapshot names the one it came from, and each PC remembers
  which snapshot its saves came from, in `players\<id>\sync.json`. A conflict means both sides
  changed since that point. The two PCs' clocks don't matter.
- **Cloud copies of the lock count.** A lock file the cloud app duplicated, such as
  `lock (Laptop's conflicted copy).json`, counts as a lock held by the PC it names.
- **PC identity.** Each PC has a random id in `config.json`. If a copied launcher folder starts
  on a different computer, it gets a new id.
- **The log.** Everything sync does is written to `logs\sync.log`. **Paths → Open sync log**
  opens it.

---

## Testing sync on a second PC

1. **Make the package.** On this PC, run `scripts\make-release.ps1`, as described under
   [Making a release](#making-a-release).
2. **Copy it over.** Copy the zip from `dist-release\` to the other PC and unzip it anywhere,
   for example `D:\playthrough-launcher`. It contains `portable.flag`, so all its data stays in
   that folder. Nothing from this PC comes with it.
3. **Set up the other PC.** Do the [First setup](#first-setup) steps there: installs, game
   folder. Then set the sync folder and a PC name under **Paths & import**.
4. **Share from this PC.** Set the same sync folder here, then **⋯ → Share this player**.
5. **Join on the other PC.** Join the player, then press **Play**. The saves should come in
   first.
6. Things worth checking:
   - Play on one PC, and while it runs, press Play on the other. It should refuse with
     "<PC> is playing this player".
   - Close the game, wait for the cloud app to finish, and press Play on the other PC. It
     should bring in the newer saves.
   - Pull the network cable, or pause the cloud app, at close. The card should show
     "↑ Send pending", and the other PC should stay locked out until you press **Sync now**.
   - Check **History** on both PCs.
   - If anything looks wrong, `logs\sync.log` on each PC shows what happened.

Tip: to try it with your real saves without risk, make a new player, import a copy of the
saves into it, and share that player.

## Making a release

Every build handed out gets its own version (see `CHANGELOG.md`). Before a release, raise it
with `scripts\bump-version.ps1 -Version 0.9.0` (numbered 0.Minor.Revision: a feature or change
raises Minor, a bug fix Revision) and add a line to the changelog. `make-release.ps1` refuses a version already tagged on
another commit, and tags the release commit `v<version>`. The window shows the version under
its title.

```powershell
powershell -ExecutionPolicy Bypass -File scripts\make-release.ps1
```

1. **Checks.** It refuses if the working tree has uncommitted changes. Pass `-AllowDirty` to
   package anyway, and the package is then labelled `-dirty`.
2. **Tests and build.** It runs the Rust tests, then builds the exe with
   `npx pnpm@10 tauri build`.
   - `-SkipTests` skips the tests.
   - `-SkipBuild` packages the exe that's already built.
3. **Packaging.** It creates `dist-release\playthrough-launcher-<version>-<branch>-<commit>\`,
   holding:
   - `playthrough-launcher.exe`;
   - `portable.flag` (leave it out with `-NoPortable`);
   - this `README.md`;
   - `VERSION.txt`, with the version, branch, commit, build time and the exe's SHA-256.
4. **Zip.** It zips that folder to `dist-release\<same name>.zip` and prints the path.

No config, players, saves or logs from this PC are included.

## Building from source

Requirements: Rust (stable), Node 22, and the WebView2 runtime.

```powershell
npx --yes pnpm@10 install --frozen-lockfile
npx --yes pnpm@10 tauri build     # exe: src-tauri\target\release\playthrough-launcher.exe
cd src-tauri; cargo test          # 36 tests: saves, sync, detection, checks, crashes, options, mods
npx --yes pnpm@10 test:ui         # 18 UI tests in Edge over a fake back end
```

The UI tests (`tests/ui`, `playwright.config.ts`) start the Vite dev server and open
`tests/ui/harness.html`, which loads the real UI with Tauri's IPC mocked by `tests/ui/fake.ts`.
They cover the tools, PC checks and fixes, install files, options, launch options, mods, the
checks before Play, FPS, minimized play and the end-of-run panels. None of it is part of
`vite build` or the release. They use the installed Microsoft Edge, so nothing is downloaded.

For development, `npx pnpm@10 tauri dev` runs the launcher with hot reload. The environment
variable `PLAYTHROUGH_LAUNCHER_ROOT=<folder>` points a copy at a separate data folder. That's
handy for running two "PCs" side by side on one machine against one sync folder.

## Code layout

- **`src-tauri/src/saves.rs`:** a port of `save-manager\saves.ps1`.
  - The header is at the start of blob 0: title UTF-16 at 0x28, slot at 0x128, percent as an
    f32 at 0x158.
  - A save's identity is the SHA-256 of blob 0.
  - Library folders and `info.json` use the script's format, so both tools read each other's
    entries.
  - Also covers backups, restore and import.
- **`sync.rs`:** folder sync (snapshots, lock, pull, push, conflicts, history).
- **`chapters.rs` + `defaults/chapters.json`:** the chapter list, % bands and the autosave rule
  (a title starting with `(Autosave)`).
- **`ini.rs`, `settings.rs`:**
  - the schema read from the layer's own settings.ini comments;
  - writing settings before launch, and the diff after exit.
- **`run.rs`:** the environment, launch, piped output, progress, and the steps after a run.
- **`model.rs`:** players and profiles.
- **`store.rs`:** the data folder, portable mode and `config.json`.
- **`procs.rs`:** detecting running layers, and keeping Windows awake.
- **`errors.rs`:** the troubleshooting database, matched by code, log text and crash site.
- **`setup.rs`:** PC checks and fixes, and the install file check (`release-scripts/runtimes.json`).
- **`output.rs`:** reading the layer's output: FPS, shader counts, the crash record.
- **`mods.rs`:** mods folders (list, on/off, add, remove, ReShade).
- **`release-scripts/`:** the download scripts shipped in the release's `scripts` folder.
- **`detect.rs`:** finding installs in a folder and filling in their paths.
- **`main.rs`:** the commands the UI calls.
- **`src/main.ts`, `src/api.ts`, `src/style.css`:** the UI, plain TypeScript with no framework.
- **`scripts/make-release.ps1`:** the release package.
- **`tests/ui/`:** UI tests and their fake back end (development only).

## Safety rules the launcher follows

- It never deletes a save, a player, a backup or a snapshot. Removals move to `_to_delete`,
  pruned backups go to `backups\_pruned`, and old snapshots go to the sync folder's
  `_to_delete`.
- It never writes saves while a layer is running, whether or not the launcher started it.
- It never changes `%LOCALAPPDATA%\larp\data`. That folder is only read, for import.
- It never opens a network connection. The download scripts are separate and only run when you
  run them.
- Mods are turned off by renaming, and removed to `_to_delete`.
- Windows settings change only from a fix button, administrator ones after a prompt.

## Not built yet

- Bundle logs.
