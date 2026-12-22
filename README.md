![Vice Deck: launcher and save manager for Xbox compatibility layers](docs/social-preview.png)

# Vice Deck

**Launcher and save manager for the GTA VI PC translation layers.**

Vice Deck runs **VODKA**, **Tequila**, **larp**, **MiniXS**, **Darner**, **mandy** and their forks side by side, keeping each playthrough separate with its own saves and settings. It also handles everything surrounding a session, namely backups, the save archive, profiles, DLSS 5, mods, PC checks, crash explanations, and sync between PCs. At no point does it connect to the internet.

![The Play screen: player cards, and the selected player's Play panel with its layer, profile, mods and DLSS 5 switches](docs/play.png)

## Why Vice Deck

- **Saves that follow you between PCs:** A player is shared through a folder that both PCs can see (OneDrive, Dropbox, Google Drive, a NAS, or a mapped drive). A lock keeps the player on one PC at a time, newer saves are brought in before you play, and a conflict asks which side to keep rather than overwriting either. Only saves travel, as each PC keeps its own layer, profile, and options.
- **Every playthrough on its own:** Any number of players may be made, each with its own saves, settings profile and overrides, key bindings, mods, console, and launch options. Switching between playthroughs takes a single click, and nothing is shared unless you chose to share it.
- **Any layer and any fork:** VODKA, Tequila, larp, MiniXS, Darner, mandy, and builds of each run side by side, in any version, with each layer's settings named by its own prefix (`LARP_`, `DARNER_`, `LEONIDA_`). Given a folder, Vice Deck finds the layers within it and reads each one's own `settings.ini` to learn its settings. Launch options are always passed to the layer as launch variables, including ones a layer doesn't list, which go under that layer's own prefix.
- **DLSS 5 in one switch:** DLSS 5 is turned on per player or per profile, with separate ReShade profiles that each keep their own presets, shaders, textures, and add-ons. The normal DLSS and Streamline files are left untouched.
- **DLSS, FSR and frame generation in one switch:** Built-in profiles cover DLSS Quality with frame generation, FSR Quality with FSR frame generation, DLSS 5, a steady 30 fps, and a CPU-light setup, while the DLSS preset, MFG-Unlocker, ray tracing, V-sync, and resolution are launch options. Furthermore, the layer files check verifies the Agility SDK, DLSS, Streamline, FSR, XeSS, and SDL3 files by SHA-256.
- **A crash debugger:** When the game stops, the log and the layer's crash record are matched against 19 known causes (i.e. a GPU driver reset or hang, a page file that is too small, running out of memory, damaged or missing game files, crashes in the driver or Frame Generation, and more), each with the steps that fix it.
- **Every save kept:** After each session the saves are zipped, and every new save goes into an archive sorted by chapter. Any save or backup can be restored, or copied to another player. Nothing is deleted on its own, as removed items are moved to `_to_delete`, which you can empty under Tools.
- **PC checks with fix buttons:** The GPU and driver, page file, NVIDIA shader cache, the GPU the layer runs on, GPU scheduling, controller remappers, overlays, memory, and disk are each checked, with a fix offered where one exists.
- **Downloads in one place:** Tools → Downloads lists the scripts in the `scripts` folder, and every missing file has a **Run** button beside it. Each run first shows the exact command and states that it will go online. Although the scripts download files, Vice Deck itself contains no network code, which is checked at every build.
- **Frame rate report after every run:** The average, median, and 1% low FPS are computed from the layer's own frame times, along with whether the run was mostly GPU-bound, CPU-bound, or at the game's frame limit, as read from Windows' GPU counters.
- **Shader warm-up:** One Prepare button (Quick or Full) gets a layer ready and says when it needs doing again, with progress, an ETA, and a live FPS readout while playing.
- **Mods:** Mods folders are kept per layer and per player, switched on and off by renaming, with ReShade and VISE supported.
- **Ready for other languages:** All on-screen text lives in a single file built into the exe (`locales/en.json`). Only English ships at present.

## What It Does

- **Players:** Each playthrough has its own saves folder, settings profile and per-player overrides, key bindings, mods choice, and launch options.
- **Play panel:** Everything relevant before a run sits on one panel, namely the layer, profile, console, mods, DLSS 5, launch options, and the Back up, Prepare, and Play buttons. **Show command** gives the exact command and variables that Play would use.
- **Saves:** The Saves window holds the live slots, every archived save, and the backups, and can restore any of them.
- **Layers:** Any number of VODKA and larp builds run side by side, found by searching the launcher's folder, each with its own cache, DLSS, Streamline, SDL, and shader folders.
- **Mods:** See [Mods](docs/USER-GUIDE.md#mods).
- **DLSS 5 (experimental):** A switch points the layer at a separate DLSS 5 folder (containing ReShade, RenoDX's DLSS 5 add-on, and NVIDIA's model for your card). See [DLSS 5](docs/USER-GUIDE.md#dlss-5).
- **Profiles and ReShade profiles:** A settings profile can carry DLSS 5, its ReShade profile, the console, and launch options, such that "Steady 30" and "Max detail + DLSS 5" are one switch apart. Built-in presets, profiles imported from other layers' `settings.ini`, and fully separate ReShade profiles are all available. See [Settings profiles](docs/USER-GUIDE.md#settings-profiles-and-overrides).
- **Troubleshooting:** A crash or a failed start is matched against known causes, with the steps to resolve it.
- **Sync between PCs (optional):** This covers both the live saves and each player's whole save library. See [Sync between PCs](docs/USER-GUIDE.md#sync-between-pcs).
- **Update from a zip:** A release zip that you downloaded is picked, checked, put in place, and started. See [Updating](docs/USER-GUIDE.md#updating-to-a-new-version).
- **larp's own save folder (optional):** Per player, `%LOCALAPPDATA%\larp\data` can be kept in step, so that larp started on its own continues the same playthrough.

The launcher never goes online, i.e. it has no update check, no telemetry, and no downloads, updating only from a zip that you pick. The download scripts it ships are separate and run only when you run them.

## Getting Started

1. Download the latest release zip and unpack it anywhere. It is portable, such that everything it writes stays within that folder (see [Running it](docs/USER-GUIDE.md#running-it)).
2. Run `vice-deck.exe`. Windows 10 and 11 already include the WebView2 runtime it requires.
3. The **Getting started** panel on Play walks through the remaining steps: choosing the game folder, adding a layer, making a player, and bringing in any saves you already have.
4. Select the player and press **Play**. After an NVIDIA driver update, press **Prepare** once per layer beforehand.

The [user guide](docs/USER-GUIDE.md) covers every screen.

## Requirements

- Windows 10 or 11, 64-bit.
- A layer (VODKA, larp, Suspect and others) and the game files it runs.
- For DLSS, an NVIDIA RTX card. DLSS 5 requires an RTX 20 series card or newer and, for its 310.9.16 model, NVIDIA driver 615 or newer.

## Safety

Nothing is deleted on its own, as removed saves, players, backups, and mods are moved to `_to_delete`; Tools shows its size and empties it when you say so. Saves are never written while a layer is running, and Windows settings change only from a fix button, with administrator changes made only after a prompt. The full list is given in [Safety rules](docs/USER-GUIDE.md#safety-rules-the-launcher-follows).

## Documentation

- [User guide](docs/USER-GUIDE.md): every screen and option, sync, DLSS 5, mods, and troubleshooting.
- [Developing](docs/DEVELOPING.md): building, tests, releases, and the code layout.
- [Changelog](CHANGELOG.md): what changed in each version.

## Building

```powershell
npx --yes pnpm@10 install --frozen-lockfile
npx --yes pnpm@10 tauri build
```

Rust (stable) and Node 22 are required. Tests and releases are described in [Developing](docs/DEVELOPING.md).

## Versions

Versions are numbered Major.Minor.Revision, where a feature or change raises Minor and a bug fix raises Revision, with `-rc.N` marking a release candidate handed out for testing. Each release is tagged `v<version>`.
