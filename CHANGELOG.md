# Changelog

Every build that was handed out has its own version, numbered 0.Minor.Revision: a feature or
other change raises Minor, a bug fix on that build raises Revision. Versions before 0.8.0 were
given afterwards: those builds still call
themselves 0.1.0 inside (window, VERSION.txt), so tell them apart by commit. Each version is a
git tag (`v0.4.0` …) on its commit.

| Version | Commit | Branch | What changed |
|---|---|---|---|
| 0.12.4 | (this tag) | main | DLSS 5 and its ReShade setup are one choice (Off, On with the install's ReShade setup, or On with a ReShade profile), Off by default: the player's choice, else the settings profile's. The install's DLSS 5 launch option no longer turns it on. ReShade profiles have their own Addons folder: add .addon64 files or a zip, turn each on or off; the DLSS 5 add-on is copied in from the install before each run |
| 0.12.3 | (this tag) | main | An install whose DLSS folder has nvngx_dlss.dll but no nvngx_dlssd.dll is warned about: Ray Reconstruction then comes from the copy the NVIDIA driver downloaded, which may be another version |
| 0.12.2 | (this tag) | main | ReShade profiles load only the preset's effects by default ("Load only the preset's effects", a switch on each profile): an imported shader pack compiled in full held the game from its first DLSS frame long enough for the DLSS 5 add-on to show "NR needs the Streamline setting". The DLSS 5 dialog explains that message |
| 0.12.1 | (this tag) | main | Fix: a DLSS 5 run moves the ReShade.ini and ReShade.log that runs before 0.10.3 left beside the game's exe to _to_delete (no ReShade reads them now; the one in use is in dlss5\reshade or the ReShade profile), unless a ReShade of your own is installed there |
| 0.12.0 | (this tag) | main | Settings profiles can carry DLSS 5, a ReShade profile and launch options (order: install, profile, player). Built-in presets (DLSS 5, VODKA's RTX and FSR setups, Steady 30, Light on the CPU). Import from other installs lists every settings.ini found and makes profiles from the ticked ones. ReShade profiles: a ReShade setup of its own per profile, with presets, shaders and textures (and shared folders), made from the current DLSS 5 setup, a folder, a zip or empty; shader pack zips, export, open folder. The Play panel shows what the profile brings and has a ReShade select |
| 0.11.1 | (this tag) | main | Fix: choosing a launch option on the Play panel no longer folds the launch options shut. The while-playing switches (show FPS and frame time, minimize the launcher) are on the Play panel too |
| 0.11.0 | (this tag) | feature/dlss5 | Players is now Play. The selected player's Play panel holds install, profile, console, mods (with Manage…), DLSS 5 (with Set up…), larp's own save folder and sync, each saved as it changes, with the other launch options folded underneath; a Getting started panel lists the first steps. Sync: a player not yet shared says so, with Share buttons in the Play panel and the sync settings (choosing a folder alone copies nothing). New per-player switch keeps larp's own save folder in step. Mods: a VISE switch, larp's other mods folders listed, and a warning when an install's extra environment sets LARP_NO_MODS=1 (DLSS 5 refuses to start on one). Docs split into README, docs/USER-GUIDE.md and docs/DEVELOPING.md, all shipped in the release |
| 0.10.3 | (this tag) | feature/dlss5 | Fix: DLSS 5's ReShade read its settings and looked for add-ons beside the layer's exe, so the RenoDX add-on never loaded; RESHADE_BASE_PATH_OVERRIDE now points it at its own folder, ReShade.ini tells the add-on where the model is (NRRuntimePath), and LoadFromDllMain=1 is taken out. The DLSS 5 check warns when the NVIDIA driver is older than the model's 615.00 |
| 0.10.2 | (this tag) | feature/dlss5 | A player's Archive button is now Saves; its views are Live slots, All saves, Backups, in that order, and the open one is coloured |
| 0.10.1 | (this tag) | feature/dlss5 | Fix: with DLSS 5 on, ReShade refused to load under the layer (Windows error 1114); the launcher now sets RESHADE_DISABLE_LOADING_CHECK=1 for those runs |
| 0.10.0 | (this tag) | feature/dlss5 | DLSS 5 reworked as a switch with its own folder: Get-DLSS5.cmd gets DLSS 310.9.16, ReShade 6.8.0 add-on build, RenoDX DLSS 5 10.8.0 and the model for the card (NVIDIA's signed build for RTX 50, ShortFuse's patched build for RTX 20/30/40) into dlss5\; a DLSS 5 launch option points the layer there and leaves dlss\ and streamline\ alone |
| 0.9.0 | (this tag) | feature/dlss5 | DLSS 5 (experimental) through ReShade and RenoDX's DLSS 5 add-on: set up in Tools, on/off per folder and per player, DLSS 5 PC check (files, RTX 50); the ReShade helper loads add-ons early |
| 0.8.0 | (this tag) | feature/vodka-tools | MFG-Unlocker launch option (sets `LARP_MFG_UNLOCKER` to `mfg\MFGUnlocker.dll` beside the layer); `get-runtimes.ps1` gets every runtime by default; a cache folder inside a `.larp-root` tree is only refused for a source build (others get a warning); version shown in the window; one version per build (`scripts\bump-version.ps1`, checked by `make-release.ps1`). Briefly packaged as "0.6.1". |
| 0.7.0 | f0f1420 | feature/vodka-tools | Find installs next to the launcher: dialog with every install, progress bar, "one folder further up" switch (off by default) |
| 0.6.0 | 9a36373 | feature/vodka-tools | PC checks, install file check and download scripts, crash explanations, FPS, launch options, shader preparation modes, mods, minimize while playing |
| 0.5.0 | 06cca8a | feature/folder-sync | Chapters from the full mission list; copy saves to the save manager |
| 0.4.1 | 32556e2 | feature/folder-sync | Fix: the run view stops progress work once pipelines are loaded (CPU while playing) |
| 0.4.0 | 9cb19cf | feature/folder-sync | Detect installs from a folder (with fixes for the folder picker and save import) |
| 0.3.0 | ec91fa7 | feature/folder-sync | README for every feature; release script |
| 0.2.0 | 9e4d012 | feature/folder-sync | Sync a player's saves between PCs through a shared folder |
| 0.1.0 | 4cf1eb3 | main | First version: players, profiles, save archive, launching |
