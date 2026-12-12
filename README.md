# Playthrough Launcher

Tauri 2 launcher for larp-family layers (larp, VODKA): players with their own saves, settings
profiles with per-player overrides, a backup + archive of the saves every time the game closes,
and an archive sorted by chapter. Spec: v0.1 draft, 2026-12-12.

## Run

`release\playthrough-launcher.exe`. `portable.flag` beside it keeps `config.json`, profiles,
schemas and `players\` in that folder (paths inside it are stored relative). Without the flag
everything goes to `%APPDATA%\playthrough-launcher`.

First setup on the main PC:
1. Installs → **Find installs next to the launcher** (scans `D:\Games` for `larp-v*` /
   `vodka-v*` with `target\release\*.exe`); set each cache folder (both VODKA installs share
   `vodka-v0.5.5-cache`) and save.
2. Paths & import → game folder (the one with `game_scarlett_master.exe`), save-manager folder.
3. Players → **+** → "Zac"; Paths & import → **larp's default folder** (copies the saves) and
   **Import library** (copies `save-manager\library`, same hashes).
4. Settings → **+ From a settings.ini…** → `vodka-v0.5.5-data\7952987A\settings.ini` becomes a
   profile; **Read schema from a settings.ini…** gives each install its key descriptions.

## Build

```
npx pnpm@10 install --frozen-lockfile
npx pnpm@10 tauri build
cd src-tauri && cargo test
```

## Layout

- `src-tauri/src/saves.rs` — port of `save-manager\saves.ps1` (header at blob 0: title 0x28
  UTF-16, slot 0x128, percent f32 0x158; identity = SHA-256 of blob 0; library folders and
  `info.json` in the script's format, so both tools read each other's entries).
- `chapters.rs` + `defaults/chapters.json` — chapter list, % bands, autosave rule (`(Autosave)` title prefix).
- `ini.rs`, `settings.rs` — schema from the layer's own settings.ini comments; write before launch, diff after exit.
- `run.rs` — environment (all `LARP_*`/`VODKA_*` stripped from the parent first), launch, piped output, progress, post-run.
- `defaults/layer_kinds.json`, `defaults/errors.json` — written beside the config on first start; user-editable.
- `sync.rs` — optional folder sync of one player's live saves between PCs (off until a sync folder is
  set under Paths & import). Immutable snapshots with parent links in `<folder>\playthrough-sync`,
  a lock taken at game start and removed at game end (15 s re-check for two PCs pressing Play at
  once), pull before launch, push after exit, keep-one-side conflicts (every side is archived),
  sync history with session start and end. Log: `logs\sync.log`. Tests: `cargo test sync`.

Not built yet: NVIDIA shader heap (elevated, 15.3), Full first-time prepare, Bundle logs.
