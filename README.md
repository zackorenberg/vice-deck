# Playthrough Launcher

A Windows launcher for the larp-family compatibility layers (**larp** and **VODKA**). It keeps
each playthrough apart as a **player**, with its own saves, settings and history, and handles
what's around a session: backups, the archive of every save, layer installs, mods, PC checks
and, optionally, sync between two PCs.

![The Play screen: player cards, and the selected player's Play panel with its install, profile, mods and DLSS 5 switches](docs/play.png)

The launcher never connects to the internet. It has no updater, no telemetry and no downloads;
the download scripts it ships are separate, and run only when you run them.

## What it does

- **Players.** Each playthrough has its own saves folder, settings profile and per-player
  overrides, key bindings, mods choice and launch options.
- **Play panel.** Everything that matters before a run is on one panel: install, profile,
  console, mods, DLSS 5, the launch options, and Back up / Preload / Play.
- **Saves.** After every session the saves are zipped, and new saves are archived by chapter.
  The Saves window has the live slots, every archived save and the backups, and restores any
  of them.
- **Installs.** Any number of VODKA and larp builds side by side, found by searching the
  launcher's folder, each with its own cache, DLSS, Streamline, SDL and shader folders.
- **Mods.** Per-install and per-player mods folders, on/off by renaming, ReShade, and a VISE
  switch. See [Mods](docs/USER-GUIDE.md#mods).
- **DLSS 5 (experimental).** A switch that points the layer at a separate DLSS 5 folder
  (ReShade, RenoDX's DLSS 5 add-on and NVIDIA's model for your card), leaving the normal DLSS
  and Streamline alone. See [DLSS 5](docs/USER-GUIDE.md#dlss-5).
- **Profiles and ReShade profiles.** A settings profile can turn DLSS 5 on and pick its own
  ReShade setup, so "Steady 30" and "Max detail + DLSS 5" are one switch apart. Built-in
  presets, profiles imported from other installs' `settings.ini`, and ReShade profiles with
  their own presets, shaders and textures. See
  [Settings profiles](docs/USER-GUIDE.md#settings-profiles-and-overrides).
- **PC checks and fixes.** GPU and driver, page file, shader cache, the layer's files, each
  with a fix button where one exists.
- **Troubleshooting.** A crash or a failed start is matched against known causes, with steps.
- **Sync between PCs (optional).** A shared player's game saves go through a folder both PCs
  can see (Dropbox, Google Drive, a mapped drive), with a lock so it's played on one PC at a
  time. See [Sync between PCs](docs/USER-GUIDE.md#sync-between-pcs).
- **larp's own save folder (optional).** Per player, keep `%LOCALAPPDATA%\larp\data` in step,
  so larp started on its own continues the same playthrough.

## Getting started

1. Download the latest release zip and unpack it anywhere. It is portable: everything it
   writes stays in that folder (see [Running it](docs/USER-GUIDE.md#running-it)).
2. Run `playthrough-launcher.exe`. Windows 10 and 11 already have the WebView2 runtime it needs.
3. The **Getting started** panel on Play walks through the rest: choose the game folder, add a
   layer install, make a player, and bring in saves you already have.
4. Select the player and press **Play**. After an NVIDIA driver update, press **Preload** once
   per install first.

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
