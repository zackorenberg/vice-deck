# Vice Deck

**Launcher and save manager for the GTA VI PC translation layers.**

Vice Deck runs **VODKA**, **larp** and their forks side by side, keeps every playthrough apart
with its own saves and settings, and handles everything around a session: backups, the save
archive, profiles, DLSS 5, mods, PC checks, crash explanations and sync between PCs. It never
connects to the internet.

![The Play screen: player cards, and the selected player's Play panel with its layer, profile, mods and DLSS 5 switches](docs/play.png)

## Why Vice Deck

- **Saves that follow you between PCs.** Share a player through a folder both PCs see
  (OneDrive, Dropbox, Google Drive, a NAS or mapped drive). A lock keeps it on one PC at a
  time, newer saves come in before you play, and a conflict asks which to keep instead of
  overwriting. Only saves travel: each PC keeps its own layer, profile and options.
- **Every playthrough on its own.** Any number of players, each with its own saves, settings
  profile and overrides, key bindings, mods, console and launch options. Switch playthroughs
  with one click; nothing is shared that you didn't choose to share.
- **Works with any layer and any fork.** VODKA, larp and builds of either, any version, side
  by side. Point it at a folder and it finds the layers there, reads each one's own
  `settings.ini` to learn its settings, and adapts: a resolution goes through `settings.ini`
  where the layer has it and through the launch environment where it doesn't.
- **One-click DLSS 5.** Turn DLSS 5 on per player or per profile, with separate ReShade
  profiles that each keep their own presets, shaders, textures and add-ons. The normal DLSS
  and Streamline files are left alone.
- **DLSS, FSR and frame generation in one switch.** Built-in profiles for DLSS Quality with
  frame generation, FSR Quality with FSR frame generation, DLSS 5, a steady 30 fps, and a
  CPU-light setup; the DLSS preset, MFG-Unlocker, ray tracing, V-sync and resolution are
  launch options. The layer files check verifies the Agility SDK, DLSS, Streamline, FSR, XeSS
  and SDL3 files by SHA-256.
- **A crash debugger.** When the game stops, the log and the layer's crash record are matched
  against 19 known causes (a GPU driver reset or hang, a page file that's too small, out of
  memory, damaged or missing game files, crashes in the driver or Frame Generation, and more),
  with the steps that fix them.
- **Every save kept.** After each session the saves are zipped, and every new save goes into
  an archive sorted by chapter. Restore any save, any backup, or copy a save to another player.
  Nothing is ever deleted: removed things move to `_to_delete`.
- **PC checks with fix buttons.** GPU and driver, page file, the NVIDIA shader cache, the GPU
  the layer runs on, GPU scheduling, controller remappers, overlays, memory and disk, each with
  a fix where one exists.
- **Downloads in one place.** Tools → Downloads lists the scripts in the `scripts` folder, and
  every missing file has **Run** beside it. Each run first shows the exact command and says it
  will go online; the scripts download, Vice Deck itself has no network code (checked at build).
- **Frame rate report after every run.** Average, median and 1% low FPS from the layer's own
  frame times, and whether the run was mostly GPU-bound, CPU-bound or at the game's frame
  limit, from Windows' GPU counters.
- **Shader warm-up.** Preload after a driver update, or prepare shaders in full, balanced or
  fast mode, with progress, ETA and a live FPS readout while playing.
- **Mods.** Per-layer and per-player mods folders, on and off by renaming, ReShade and VISE.
- **Ready for other languages.** All on-screen text is in one file built into the exe
  (`locales/en.json`); English ships today.

## What it does

- **Players.** Each playthrough has its own saves folder, settings profile and per-player
  overrides, key bindings, mods choice and launch options.
- **Play panel.** Everything that matters before a run is on one panel: layer, profile,
  console, mods, DLSS 5, the launch options, and Back up / Preload / Play.
- **Saves.** The Saves window has the live slots, every archived save and the backups, and
  restores any of them.
- **Layers.** Any number of VODKA and larp builds side by side, found by searching the
  launcher's folder, each with its own cache, DLSS, Streamline, SDL and shader folders.
- **Mods.** See [Mods](docs/USER-GUIDE.md#mods).
- **DLSS 5 (experimental).** A switch that points the layer at a separate DLSS 5 folder
  (ReShade, RenoDX's DLSS 5 add-on and NVIDIA's model for your card). See
  [DLSS 5](docs/USER-GUIDE.md#dlss-5).
- **Profiles and ReShade profiles.** A settings profile can carry DLSS 5, its ReShade profile,
  the console and launch options, so "Steady 30" and "Max detail + DLSS 5" are one switch
  apart. Built-in presets, profiles imported from other layers' `settings.ini`, and fully
  separate ReShade profiles. See
  [Settings profiles](docs/USER-GUIDE.md#settings-profiles-and-overrides).
- **Troubleshooting.** A crash or a failed start is matched against known causes, with steps.
- **Sync between PCs (optional).** Live saves and each player's whole save library. See
  [Sync between PCs](docs/USER-GUIDE.md#sync-between-pcs).
- **Update from a zip.** Pick a release zip you downloaded; it's checked, put in place and
  started. See [Updating](docs/USER-GUIDE.md#updating-to-a-new-version).
- **larp's own save folder (optional).** Per player, keep `%LOCALAPPDATA%\larp\data` in step,
  so larp started on its own continues the same playthrough.

The launcher never goes online: no update check, no telemetry and no downloads (it updates only
from a zip you pick). The download scripts it ships are separate, and run only when you run them.

## Getting started

1. Download the latest release zip and unpack it anywhere. It is portable: everything it
   writes stays in that folder (see [Running it](docs/USER-GUIDE.md#running-it)).
2. Run `vice-deck.exe`. Windows 10 and 11 already have the WebView2 runtime it needs.
3. The **Getting started** panel on Play walks through the rest: choose the game folder, add a
   layer, make a player, and bring in saves you already have.
4. Select the player and press **Play**. After an NVIDIA driver update, press **Preload** once
   per layer first.

The [user guide](docs/USER-GUIDE.md) covers every screen.

## Requirements

- Windows 10 or 11, 64-bit.
- A layer (VODKA or larp) and the game files it runs.
- For DLSS, an NVIDIA RTX card. DLSS 5 needs an RTX 20 series or newer and, for its 310.9.16
  model, NVIDIA driver 615 or newer.

## Safety

- Nothing is ever deleted: removed saves, players, backups and mods move to `_to_delete`.
- Saves are never written while a layer is running.
- Windows settings change only from a fix button, administrator ones after a prompt.

The full list is in [Safety rules](docs/USER-GUIDE.md#safety-rules-the-launcher-follows).

## Documentation

- [User guide](docs/USER-GUIDE.md): every screen and option, sync, DLSS 5, mods,
  troubleshooting.
- [Developing](docs/DEVELOPING.md): building, tests, releases and the code layout.
- [Changelog](CHANGELOG.md): what changed in each version.

## Building

```powershell
npx --yes pnpm@10 install --frozen-lockfile
npx --yes pnpm@10 tauri build
```

Rust (stable) and Node 22 are needed. Tests and releases are in
[Developing](docs/DEVELOPING.md).

## Versions

Numbered 0.Minor.Revision: a feature or change raises Minor, a bug fix raises Revision. Each
release is tagged `v<version>`.
