# Developing Vice Deck

How to build, test and release it, and where the code is. For using it, see the
[user guide](USER-GUIDE.md).

## Building from source

Requirements: Rust (stable), Node 22, and the WebView2 runtime.

```powershell
npx --yes pnpm@10 install --frozen-lockfile
npx --yes pnpm@10 tauri build     # exe: src-tauri\target\release\vice-deck.exe
cd src-tauri; cargo test          # 156 tests: saves, sync, updates, detection, checks, crashes, options, mods, DLSS 5, ReShade profiles
npx --yes pnpm@10 test:ui         # 80 UI tests in Edge over a fake back end
```

Four Rust tests read real layer folders, a real save library and the real PC (layer detection,
parity with `saves.ps1`, a real `settings.ini`, the PC checks). They are skipped unless
`VD_REAL_DIR` names the folder that holds those folders, e.g. `$env:VD_REAL_DIR = "D:\Games"`.

The UI tests (`tests/ui`, `playwright.config.ts`) start the Vite dev server and open
`tests/ui/harness.html`, which loads the real UI with Tauri's IPC mocked by `tests/ui/fake.ts`.
They cover the tools, PC checks and fixes, install files, options, launch options, mods, the
checks before Play, FPS, minimized play, the end-of-run panels, the Play panel's switches,
sharing for sync, the Saves window, VISE, DLSS 5, shared libraries, layer types, Show command,
Settings and the layer page. `UI_PORT` picks another port than 1431, for two copies at once. None of it is part of
`vite build` or the release. They use the installed Microsoft Edge, so nothing is downloaded.

For development, `npx pnpm@10 tauri dev` runs the launcher with hot reload. The environment
variable `PLAYTHROUGH_LAUNCHER_ROOT=<folder>` points a copy at a separate data folder. That's
handy for running two "PCs" side by side on one machine against one sync folder.

## Making a release

Every build handed out gets its own version (see [CHANGELOG.md](../CHANGELOG.md)). Before a release, raise it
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
3. **Packaging.** It creates `dist-release\vice-deck-<version>-<branch>-<commit>\`,
   holding:
   - `vice-deck.exe`;
   - `portable.flag` (leave it out with `-NoPortable`);
   - `README.md` and the `docs` folder;
   - `VERSION.txt`, with the version, branch, commit, build time and the exe's SHA-256.
4. **Zip.** It zips that folder to `dist-release\<same name>.zip` and prints the path.

No config, players, saves or logs from this PC are included.

## On-screen text

Every piece of text the launcher shows is in `locales/en.json`, keyed by area (`ui.playPanel.*`
for the interface, `sync.*`, `setup.*` and so on for back-end messages). Vite bundles the file
into the interface and the back end reads it with `include_str!`, so it ships inside the exe.

- The interface uses `tr("key", { name: value })` from `src/i18n.ts`; the back end uses
  `tr!("key", name = value)` from `src-tauri/src/i18n.rs`.
- `{name}` is replaced by a value. `{n|one form|other form}` picks the first form when `n` is 1:
  `"{n|{n} save|{n} saves} archived"`.
- `npx pnpm@10 check:strings` (also run by `pnpm build`, so by every release) fails on any
  text left in a `src/*.ts` file or the Rust sources outside the locale file, on keys used but
  missing from it, and on keys no longer used. Code values that look like words go in
  `scripts/strings-allowed.txt`.
- Another language is a second file with the same keys. Both `src/i18n.ts` and `i18n.rs` have
  a `setLocale` / `set_locale` that lays one over English; missing keys stay English.
- The layer types (`defaults/layer-types/`), the known crash causes (`errors.json`) and the
  chapter list (`chapters.json`) are data files of their own and stay in English for now.
- In the code a layer is still an `Install` (`config.installs`, `install` fields): only the
  words on screen changed in 0.13.0, so existing data reads as before.

## Code layout

- **`src-tauri/src/saves.rs`:** a port of `save-manager\saves.ps1` (kept in `legacy\save-manager\`, with the Python GUI in `legacy\save-manager-gui\`; neither is built or shipped).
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
- **`mods.rs`:** mods folders (list, on/off, add, remove, ReShade) and the VISE switch.
- **`dlss5.rs`:** DLSS 5's own folder beside the layer, its ReShade.ini, and what a run sets.
- **`larpdir.rs`:** keeping larp's own save folder in step with a player (opt-in).
- **`defaults/layer-types/` + `layertypes.rs` + `kinds.rs`:** what each layer type takes. One file
  per type; `extends` names the file it builds on (`larp-family.json`), and `options` lists
  launch options: a name from `options.json`, `{ "use": name, ... }` to change part of one, or a
  whole one. Files are joined as JSON: fields one by one, lists of things with a `key`, `id` or
  `value` by that name (`"remove": true` drops one), other lists whole, `null` drops a field.
  `{prefix}` becomes the first of `prefixes`. `versions` holds what differs for a layer before
  or since a version. `layertypes::check` is what a file has to pass.
  An option's `to` says where its value goes: a variable (`env`), an argument for the layer
  (`arg`) or the game (`gameArg`), an entry in one shared variable (`startRow`, `append`).
- **`prepare.rs`:** the Prepare job. Each type file's `prepare` names its steps (tools of
  `run::tool_start`) for Quick and Full, the settings the shaders are made for, and the variables
  that don't matter. `judge` decides what a step came to; `facts` and `compare` are the record in
  `prepared\`. The window only shows the job (the `prepare` event, and `job` in the state).
- **`starts.rs` + `testdata/starts.txt`:** every start of every type, as recorded. A change to a
  type or to `run::assemble` shows there; `UPDATE_STARTS=1 cargo test starts` accepts it.
- **`libraries.rs` + `src/libraries.ts`:** the shared libraries: one folder per library and
  version, checked against `runtimes.json` (`library` and `version` on a component). A type's
  `libraries` entry with a `version` can be shared; `"version": null` can't. `effective` gives a
  start the layer with its shared folders filled in, and `place` links or copies what has to be
  beside the exe. `Install.libraries` holds the choice; a library that isn't ready is left out.
- **`freeup.rs` + `src/freeup.ts`:** Free up space: which copies of shared libraries no layer reads
  (`plan`), and moving them (`free`). A new way for a layer to be told of a library folder has to be
  known in `read_layer` too, or a file still in use could be listed.
- **`recycle.rs`:** one file to the Recycle Bin, or an error: never erased where there is none.
- **`release-scripts/`:** the download scripts shipped in the release's `scripts` folder.
- **`typefiles.rs` + `src/typefiles.ts`:** the `layer-types` folder in the data folder: read at start
  and on Reload, and which files are new or changed (`layer-types-seen.json`).
  [LAYER-TYPES.md](LAYER-TYPES.md) has every field; a test fails when one is missing there.
- **`recognise.rs`:** which type an exe is, scored from the types' `detect` blocks.
- **`zips.rs`:** the one place that unpacks zips (updates, backups, ReShade profiles, layers).
- **`layerzip.rs` + `src/layerzip.ts`:** Import a zip: what a release zip holds, and unpacking it
  into a new folder, which `detect.rs` then reads.
- **`detect.rs`:** finding installs in a folder and filling in their paths, where the types say.
- **`cmdvars.rs` + `src/cmdvars.ts`:** variables a layer's `.cmd` files set, read as text and offered.
- **`layerdata.rs`:** a layer's own data folder: its untouched settings.ini (the settings
  list's source, written by a short `Reference` start) and its other ini files.
- **`discover.rs`:** the options a layer has, from its docs, its help and its exe; kept per exe.
- **`pipelines.rs`:** the pipeline library (collect after a run, copy into a layer's cache).
- **`portable.rs`:** the portable copy (plan with sizes, copy with progress, relative config).
- **`perf.rs`:** the session's frame rate, and its details (per-report samples, draws per
  frame, bands and the slowest moments), written as `run-<time>.perf.json`.
- **`main.rs`:** the commands the UI calls.
- **`preview.rs` + `src/startcmd.ts`:** Show command: the start Play would make, put together by
  `run::assemble` itself, with the place each variable comes from.
- **`trash.rs` + `src/trash.ts`:** the `_to_delete` folders: sizes, and emptying the ones that
  don't hold copies of saves. It erases only names it was given, and never follows a link.
- **The interface** is plain TypeScript with no framework, one flat folder (`check:strings` reads
  `src/*.ts`):
  - `main.ts`: the state, the page frame, events, and the Play, Settings, Layers, Options & paths
    and Running pages. The other pages read its state and change it through the `set…` functions
    near its top.
  - `saves.ts` (Saves window, sync, the way to Play), `profiles.ts` (making profiles, ReShade
    profiles), `tools.ts` (Tools, Troubleshooting), `mods.ts` (Mods and DLSS 5 dialogs),
    `details.ts` (frame-rate details, check rows).
  - `ui.ts`: what every page is built from: `h`, buttons, toasts, dialogs, `ask`, `askText`,
    pickers, and `form`, which keeps what was typed when a page is drawn again.
  - `files.ts`: the one table of a layer's files. `api.ts`: the commands and their types.
    `style.css`: the look.
- **`scripts/make-release.ps1`:** the release package.
- **`tests/ui/`:** UI tests and their fake back end (development only).

## Not built yet

- Bundle logs.

