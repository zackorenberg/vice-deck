# Vice Deck: user guide

The full manual. For an overview, see the [README](../README.md).

## Contents

1. [Running it](#running-it)
2. [Where files go](#where-files-go)
   - [Updating to a new version](#updating-to-a-new-version)
3. [First setup](#first-setup)
4. [Players](#players)
5. [Playing](#playing)
6. [After the game closes](#after-the-game-closes)
7. [Settings profiles and overrides](#settings-profiles-and-overrides)
8. [The archive](#the-archive)
9. [Layers](#layers)
   - [The layer page](#the-layer-page)
   - [Adding a layer type](#adding-a-layer-type)
10. [Options and paths](#options-and-paths)
11. [Tools](#tools)
12. [PC checks](#pc-checks)
13. [Shared libraries](#shared-libraries)
14. [Layer files and download scripts](#layer-files-and-download-scripts)
15. [Launch options](#launch-options)
16. [Mods](#mods)
17. [DLSS 5](#dlss-5)
18. [Troubleshooting](#troubleshooting)
19. [Sync between PCs](#sync-between-pcs)
20. [Testing sync on a second PC](#testing-sync-on-a-second-pc)
21. [Safety rules the launcher follows](#safety-rules-the-launcher-follows)

---

## Running it

Run `vice-deck.exe`. It's one file of about 9 MB. It needs the Microsoft Edge
WebView2 runtime, which Windows 10 and 11 already have.

**Portable mode:** with a file named `portable.flag` beside the exe, everything the launcher
writes goes in that folder: config, profiles, players, logs. Paths inside that folder are
stored relative, so you can move the folder or copy it to another drive.

Without `portable.flag`, everything goes to `%APPDATA%\playthrough-launcher` (the folder keeps the launcher's first name, so an upgrade finds its data).

Release packages from `scripts\make-release.ps1` include `portable.flag`.

## Updating to a new version

A release zip holds only the program and its documents (`vice-deck.exe`, `portable.flag`,
`README.md`, `CHANGELOG.md`, `VERSION.txt`, `docs\`, `scripts\`), never data.

**From 1.0.0-rc.1: Tools → Update → Update from a zip...** Download the release zip yourself
(Vice Deck never goes online), then pick it there.

1. The zip is read without unpacking it. Its `vice-deck.exe` must match the SHA-256 written in
   its own `VERSION.txt`; if it doesn't, the update can't go ahead (download it again). The
   dialog shows both versions and warns when the zip isn't newer.
2. **Update to <version> and restart** puts the zip's program files beside `vice-deck.exe`.
   Each file it replaces moves to `_to_delete\update-<time>\`, so going back is copying those
   back. Your own `portable.flag` stays. Anything else in the zip (such as a `players\` folder)
   is ignored, and nothing outside the program files is touched.
3. Vice Deck closes and starts the new version. It refuses while a game is running.

**By hand** (any version):

1. Close the launcher (and the game).
2. Unzip the new release **into the launcher's folder**, replacing the files it asks about.
   Your players, saves, profiles, ReShade profiles, layers and settings are untouched: none of
   them are in the zip.
3. Start `vice-deck.exe`. If the release ships a newer chapter list, it is put in place with the
   missions you assigned, and your old file is kept as `chapters.v<N>.json.bak`. From 1.0: the
   old `layer_kinds.json` and `errors.json` are kept as `<name>.old` and no longer read.

From 0.12.x: the exe is now `vice-deck.exe`; the old `playthrough-launcher.exe` can be deleted.
To try a new version first, unzip it into a new folder and copy `config.json`, `players\`,
`profiles\`, `reshade-profiles\` and `schemas\` across; both copies then work apart (don't use them
for the same synced player at once). Going back to an older version is the same unzip; data
written by a newer version is read by an older one where its format didn't change.

## Where files go

Inside the launcher's data folder (the exe's folder in portable mode):

| Path | What it holds |
| --- | --- |
| `config.json` | Layers, paths, the default layer and profile, the sync folder, this PC's name |
| `chapters.json` | The chapter list used to sort the archive. Written on first start. You can edit it. |
| `layer-types\` | Layer types you added, one `.json` each ([how](LAYER-TYPES.md)) |
| `profiles\<id>.json` | Settings profiles |
| `schemas\<layer>.json` | Each layer's settings list, read from its own `settings.ini` comments |
| `schemas\options-<sha>.json` | What "Look for options" found in a layer's exe (kept per exe build) |
| `layers\<layer>\data\` | The layer's own data folder: the untouched `settings.ini` it wrote (its settings list's source) and its other ini files. Never saves. |
| `libraries\<library>\<version>\` | The shared libraries (DLSS, Streamline...), unless another folder is chosen. `library.json` beside them says what was checked. |
| `placed-files.json` | Which files Vice Deck put in a layer's folder from the shared libraries |
| `pipeline-library\` | Every pipeline any layer found (`drawn-pipelines.txt` and the others), and `sources.json` |
| `players\<id>\` | One folder per player (below) |
| `logs\launcher.log`, `logs\sync.log` | The launcher's own log, and the sync log |
| `_to_delete\` | Anything the launcher "deletes" is moved here. See its size and empty it under [Tools](#moved-not-deleted). |

A player's folder `players\<id>\`:

| Path | What it holds |
| --- | --- |
| `player.json` | Name, colour, profile, overrides, layer, console, locked flag, notes, pins, sync id |
| `data\` | The layer's data folder for this player (`LARP_DATA_DIR`). The game's saves are in `data\7952987A\saves`. |
| `data\7952987A\settings.ini` | Written by the launcher before every launch |
| `data\bindings.ini` | Keyboard and mouse bindings. A new player gets a copy of the most recently changed one. |
| `library\` | The archive: one folder per distinct save, in the same format as `save-manager\saves.ps1` |
| `backups\saves-<time>.zip` | A zip of the whole saves folder after every session |
| `logs\` | One log per run, and `run-<time>.perf.json` beside it: the session's frame-rate details |
| `history.jsonl` | One line per session: time, layer, exit code, length, backup, saves archived |
| `sync.json`, `sync-out\` | Sync state for this PC (only for synced players) |

## First setup

1. **Layers → Detect from a folder…** Pick a layer's folder (the repo, its `portable` folder,
   `target\release`, or an unzipped release) and the form fills in. See [Layers](#layers).
   **Find layers next to the launcher** does the same for every `larp*` / `vodka*` folder up to
   three levels above the launcher.
2. **Options & paths.** Set the game folder (the one with `game_scarlett_master.exe`), and the
   save-manager folder if you want to import its library.
3. **Play → +.** Name the player. Saves you already have come in under **Options & paths →
   Import into <player>**:
   - **larp's default folder** copies your current saves into the player.
   - **Import library** copies `save-manager\library` into the player's archive.
4. **Prepare**, on Play. It makes the layer's settings list if there is none yet, then gets the
   shaders and pipelines ready. See [Prepare](#prepare). To use settings you already have,
   **Settings → + From a settings.ini…** turns the file into a profile.
5. **Perform PC and layer checks.** Tools → **Run all** under PC checks, then **Check layer
   files**. Adding a layer already checks its files and offers the checks that need
   administrator rights; the **Getting started** panel on Play keeps this step open until both
   have run on this PC.

The save managers the launcher grew out of (`saves.ps1` and the Python window) are in the
source repository's `legacy\` folder; see its `README.md`. The launcher doesn't need them.

## Players

A player is one playthrough: its own saves, archive, backups, bindings and settings
overrides. The cards on **Play** show:

- the completion % and chapter of the latest save;
- the latest mission;
- when the player last played;
- the sync state, for synced players.

Click a card to select that player, or move to it with Tab and press Enter. Under the cards, the
player's **Play panel** has everything that belongs to a run. Each choice is saved for that player
as soon as it changes:

- **Layer**, **Profile** and **Console**. The layer everyone uses by default is at the top of the
  screen.
- **Quality preset**: writes a few settings for this player. Press the lit one again to undo it. Point at one
  to see what it would change; choosing another takes the first one off.
- **<Player>'s own settings**, under these choices: every setting saved for this player, with its
  value before (the profile's or the layer's default), its value now, and whether a preset set it.
  They win over whichever profile is chosen, so they stay when you change profile. **Put back**
  drops one, **Undo <preset>** takes off what a preset wrote and keeps what you changed since, and
  **Clear all…** leaves everything to the profile. A profile shows the same list for its preset.
- **Mods** (the layer's folder, the player's own folder then the layer's, or none), with
  **Manage…** for the mod list.
- **DLSS 5 / ReShade (experimental)**: the profile's choice, off, or on with one of the setups,
  with **Set up…** for its files. It says when the files aren't set up.
- **larp's own save folder**: keep `%LOCALAPPDATA%\larp\data` in step with this player.
- **Save manager**: also copy this player's archived saves into the save manager's `library`
  folder (the Save-manager folder under Options & paths). Saves it already has (same hash) are
  skipped, and nothing already there is changed. Ticking it copies everything missing straight
  away; after that, new saves are copied at the end of each session.
- **Sync between PCs**: share the player, or see how it stands.
- **While playing:** show FPS and frame time, and minimize the launcher. These are for every
  player, and are also under Options & paths.
- **Launch options**, folded underneath: resolution, DLSS preset and the rest. The fold stays
  open while you change them.

Above them are **Show command**, **Back up now**, **Prepare** and **▶ Play**, and any warning, such
as no layer or the game exe not being found.

The card's buttons:

- **Saves:** live slots, every archived save, and backups (see [The archive](#the-archive)).
- **Settings:** this player's overrides.
- **⋯:** the player itself:
  - **Name** and **Colour**.
  - **Locked:** restores then need the player's name typed.
  - **Sync**, when a sync folder is set.
  - **Delete:** moves the whole player folder to `_to_delete`. You type the name to confirm.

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
     paths, plus the layer's extra `NAME=value` lines.
5. Starts the layer's `run` command. The **Running** screen shows the live log, a progress line
   with a rate and an estimated finish time while shaders build, and **Stop** / **Force stop**.
   Windows is kept awake during the run.
6. While a game runs, **Live log** (next to Stop) turns the reading of its lines on or off. Off,
   the log, progress and FPS on the Running screen pause and the launcher does no work per line.
   The log file is still written in full, and when the game exits the launcher reads it for
   errors and the session's FPS as usual. A preparation always shows its progress.

### Show command

**Show command** shows exactly what Play would start for this player: the command line, the folder
it starts in, and every variable with where it comes from (the layer type, the shared libraries,
Options & paths, the layer, the profile, the player or DLSS 5). It is put together the same way as
a real start, from what is saved, and starts nothing. **Copy command** copies the line; **Copy as a
.cmd file** copies text that sets the variables too, to save as a `.cmd` and run by hand. A start by
hand skips what Play does around it: it writes no `settings.ini`, puts no shared file in place and
makes no backup.

The same window is on a layer's page, under **Launch options → Command line**.

### Prepare

**Prepare** gets a layer ready before you play, so the game stutters less. The line under the
player's name says how things stand:

- **Not prepared yet:** nothing on record, or the layer's cache folder was emptied.
- **No finished preparation on record, but the cache folder already has files:** the cache was
  filled some other way, such as by playing. Prepare makes what is missing and leaves the rest.
- **Ready:** what was prepared matches what Play will use. A finished preparation is also written
  down in the cache folder (`vice-deck-prepared.json`), so another copy of Vice Deck or another
  player that uses the folder sees it too, when the layer, settings, graphics card and driver match.
- **Needs preparing again:** it says what changed: the layer's program, the graphics driver or
  card, the console, a launch option, the shader replacements, or a setting the shaders are made
  for (on VODKA: depth of field, vignette, dark edges and heat haze; from 0.9.0 also anisotropic
  filtering).
- **Needs preparing, the cache folder already has files:** nothing finished is on record for this
  version. A VODKA 0.9.0 pointed at a 0.8.x cache folder starts like this. That folder is the right
  one to use: about 10,900 of VODKA's 25,900 programs are translated again once, and the rest is kept.
- **Partly prepared:** it was stopped or a step failed. Prepare carries on with the unfinished step.

You can always play, whatever it says. The button (also on Tools, and on the layer's page) offers:

- **Quick** (recommended): the shaders, and the pipelines earlier games used.
- **Full:** everything the layer knows. Much longer. Layers with one way to prepare show one choice.
- **Single steps**, folded shut: one part on its own. They don't change the status.

The steps show on the Running page: a check of this PC, the settings list if the layer has none,
the pipelines your other layers know, then the layer's own work. A step counts as done by what the
layer said, not only because it closed. **Stop** closes the layer and starts no later step. It
carries on while you look at other pages. Nothing in the layer's cache is deleted. New
places and effects can still make some pipelines while you play.

When the layer has no settings list of its own yet, Prepare first starts the game for a moment in
the layer's own data folder: the layer writes its `settings.ini`, Vice Deck closes the game once
the file stops changing (three minutes at most) and reads the settings list from it.

## After the game closes

For a Play session, the launcher does the following:

1. **Backs up** the whole saves folder into `backups\saves-<time>.zip`. It keeps the newest 60
   (set under Options & paths) plus any you pinned. Older ones move to `backups\_pruned`.
2. **Archives** every slot whose save is new. A save's identity is the SHA-256 of its data
   blob, the same as `saves.ps1`, so each distinct save is kept once.
3. **Compares settings.** If you changed settings in the game, the **Last run** panel lists each
   change. For each one you choose:
   - **Keep for this player** makes it an override.
   - **Save to profile** writes it into the profile.
   - **Discard** drops it. The next launch rewrites `settings.ini` anyway.
4. **Matches errors.** The exit code and the end of the log are checked against the troubleshooting list,
   and matching troubleshooting entries are shown.
5. **Syncs.** For a synced player, it sends the saves and releases the lock.
6. **Frame rate.** The **Frame rate** panel shows the average, median and 1% low FPS, from the
   layer's own frame-time reports (every five seconds, with each report's median, 95th and 99th
   percentile; the run's figures pool them). 1% low means 99 % of frames were at least this
   fast. It also says what held the frame rate back most of the time: **GPU-bound** when the
   GPU's busiest engine was 90 % or more busy (Windows' GPU counters, every program on that
   engine counted as Task Manager does, read every two seconds), **CPU-bound** below that (the
   game, the layer or the CPU set the pace), or **at the game's frame limit** when the frame
   time sat at the interval the game asked for at that point (it can change during a run, for
   example 30 fps in play and 60 in menus). When the GPU load couldn't be read for most of the
   run, it says so and shows no split. The same line ends the run's summary. larp-more-better's
   reports, which have no total interval, are read too.
   **Details…** opens charts of the session: FPS over time, FPS against draws per frame (with a
   table by bands of draws and a one-line reading, such as "it drops about 5 FPS for every
   1,000 more draws per frame"), the time spent preparing each frame, the most pipelines being
   made at once, and the five slowest moments. They are kept beside the session's log, and
   **Saves → Sessions** lists every session's average and 1 % low, to compare layers on the same
   save. A layer that writes its frame rate to its own file: set **The layer's own log file** on
   its Basics tab.
7. **Records the session.** A line goes into `history.jsonl`, and the card shows a summary.

## Settings profiles and overrides

- A **profile** is a named set of `settings.ini` values. One profile is the default, and each
  player can pick another.
- A player's **overrides** sit on top of its profile. **Clear override** removes one.
- **Under each value it says where it comes from:** set here, the profile, a quality preset, or the
  layer's default. When a launch variable wins over the setting, it names the place that sets it
  (Options & paths, the layer, its launch options, the profile or the player) and the line.
- **Changed only** leaves only the settings that aren't the layer's default here. **Search** works
  with it, on names and descriptions.
- Each layer has its own **settings list**, read from the comments in the `settings.ini` it writes:
  - label and description;
  - allowed values, shown as a list or as free entry for ranges;
  - when the change takes effect;
  - which `LARP_*` variable wins over the key.

  Prepare makes the list when it is missing, and **Make it now** makes it without preparing.
  **Read the settings list from a settings.ini…** takes one from a file you pick.
- Keys the layer's list doesn't have are listed separately and are never written.
- **Duplicate**, **Rename**, **Delete** and **Make default** are on each profile.

### Making profiles

| Button (Settings) | What it does |
|---|---|
| **+ New profile** | An empty profile |
| **+ From a preset…** | A profile from a built-in starting point (below) |
| **+ Import from other layers…** | Lists every `settings.ini` other layers and layer versions wrote, newest first, with their main values. Tick the ones to keep and name them; only those become profiles. Nothing changes in those folders |
| **+ From a settings.ini…** | One file you pick |
| **Duplicate** (on a profile) | A copy of the profile under a new name: its settings, launch options and DLSS 5 / ReShade choice |

The import looks in the launcher's folder and the one above it, each layer's folder, larp's
own data folder (`%LOCALAPPDATA%\larp\data`) and the players' data folders. **Look in another
folder…** searches one more.

Built-in presets:

| Preset | Settings | DLSS 5 |
|---|---|---|
| DLSS 5 | DLSS Quality, Ray Reconstruction on, frame generation off, Reflex on | On |
| RTX: DLSS Quality + frame generation 2x | VODKA's RTX preset: DLSS Quality, DLSS frame generation 2x, Reflex on | Off |
| FSR Quality + FSR frame generation 2x | VODKA's setup for cards without DLSS frame generation | Off |
| Steady 30 | 30 fps cap, DLSS Balanced, frame generation off, Reflex on | Off |
| Light on the CPU | Draw distance 70%, crowds and traffic 75% | not set |

### DLSS 5, ReShade and launch options in a profile

Above its keys, a profile has these fields:

- **DLSS 5 / ReShade**: Off (the default), On with the layer's ReShade setup, or On with a
  ReShade profile (next section). A player's own choice on the Play panel wins; with neither,
  DLSS 5 is off. The layer's DLSS 5 launch option is no longer used.
- **Console**: Series X or Series S for every player on this profile (handy on a PC that needs
  Series S). A player's own console wins; with neither, the layer's is used.
- **Launch options**: resolution, DLSS preset and the rest, folded underneath, laid out as on
  the Play panel.

At Play the order is: the layer's built-in default, then the layer's own choice under Layers, then the player's profile, then
the player's own choices. So one profile can be "Steady 30" with DLSS 5 off and another
"Max detail" with DLSS 5 on and its own ReShade look; switching the Profile on the Play panel
switches all of it. The Play panel's DLSS 5 select says "Profile's (On)" when the value comes
from the profile.

**Resolution in a profile.** Set it under the profile's launch options. How it reaches the game
depends on the layer:

- **VODKA** takes the size at launch only (its F10 menu has no Resolution row), so the run sets
  `LARP_RESOLUTION`.
- **larp 1.3 and later** has F10 → Picture → Resolution and a `resolution` line in
  `settings.ini`. The launcher writes the profile's size into `settings.ini` and leaves
  `LARP_RESOLUTION` out, because the variable would win over F10. If you change it in F10, the
  change comes back after the game closes like any other (keep it for this player, save it to
  the profile, or discard it). A size kept that way wins over the launch option.

### ReShade profiles

A **ReShade profile** is a ReShade setup of its own, in `reshade-profiles\<name>\` in the
launcher's folder. Each one is fully separate: nothing in it is shared with another profile.
Only ReShade itself (`ReShade64.dll`) and the DLSS 5 files stay in the layer's `dlss5`
folder, as a fresh install has them. It holds:

| File or folder | What it is |
|---|---|
| `ReShade.ini` | ReShade's settings and the DLSS 5 add-on's tuning (Strength, Style, Look) |
| Presets (`*.ini`) | Which effects are on and their values; pick the one in use |
| `Shaders\`, `Textures\` | Third-party shaders (`.fx`, `.fxh`) and the textures they load |
| `Addons\` | The ReShade add-ons it loads, the DLSS 5 add-on among them |
| `Cache\` | ReShade's compiled shaders for this profile (ReShade's default is one folder in `%TEMP%` for everything) |

Profiles made before 0.12.5 used a shared `reshade-profiles\_shared` folder. At start the
launcher copies its files into every profile (a profile's own file of the same name wins, as
before) and moves the shared folder to `_to_delete`. An add-on put beside a profile's
`ReShade.ini` moves into its `Addons\` folder.

- **+ New ReShade profile…** (Settings) makes one: a copy of the DLSS 5 setup a player plays
  with now (also **Save this ReShade setup as a profile…** in the DLSS 5 dialog), a ReShade
  folder with a `ReShade.ini`, a zip (an exported profile or a ReShade setup), or empty.
- Each profile has **Import a preset…**, **Add shaders…** (files, a folder, or a shader pack's
  zip, whose `Shaders` and `Textures` go where they belong), **Add textures…**, **Open folder**,
  **Duplicate** (a full copy under a new name, without ReShade's log and cache), **Export…**
  (a zip), **Rename** and **Remove**.
- A file that's already there, and a removed profile, go to `_to_delete`.
- While DLSS 5 is on, the run points ReShade at the profile's folder
  (`RESHADE_BASE_PATH_OVERRIDE`). Before each run the launcher sets these lines in its
  `ReShade.ini` and nothing else: `AddonPath` (`.\Addons`), `EffectSearchPaths` and
  `TextureSearchPaths` (the profile's own folders only), `IntermediateCachePath` (its `Cache\`),
  `PresetPath` if none is set, and the add-on's `NRRuntimePath` (the DLSS 5 model). What you
  change in the game is saved into the profile.
- ReShade itself and the DLSS 5 files stay in the layer's `dlss5` folder and are never copied
  into a profile. Texture mods that are game mods (`.dll`, `.asi`) go under **Mods**.
- A player can pick a different ReShade profile, the layer's setup, or Off on the Play panel.
- **Add-ons:** each ReShade profile has an `Addons\` folder, and ReShade loads add-ons from it.
  **Add add-ons…** takes `.addon64` files or a zip; each has an on/off tick (off = a `.off`
  ending). At the profile's first DLSS 5 run, the add-ons beside ReShade in the layer's
  `dlss5\reshade` (the DLSS 5 add-on among them, with its settings file) are copied in once, as
  a fresh install has them, marked "from the layer". After that they're the profile's own: a
  run never copies or replaces them, so a newer add-on in the layer reaches a profile only if
  you add it there. Untick one to leave it out.
- **Load only the preset's effects (faster start)** is on for every new ReShade profile: ReShade
  compiles just the effects the preset uses. A shader pack compiled in full can take a minute or
  more at each start, and until the game draws its first DLSS frame the DLSS 5 add-on shows
  "NR needs the Streamline setting". That message also shows on a normal start if you stay in
  the menus; it turns to Active once you're in the game. Don't change the add-on's EnableHooks
  for it.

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

## Layers

A layer here is one build of a translation layer on this PC: VODKA, larp or a fork of either,
MiniXS, Darner, mandy, or a type you added. The table shows each one's name, type, cache folder
and status. For each layer Vice Deck keeps:

- name and type (VODKA, Tequila, larp, larp-more-better, MiniXS, Darner, mandy, or one you added);
- the exe;
- the cache folder, which can be shared by layers of the same type;
- optional shader-replace, DLSS, Streamline and SDL paths;
- an optional **DLSS 5 / ReShade folder**: where the layer keeps its DLSS 5 files and ReShade
  (`reshade\` inside it). Left empty, it is `dlss5\` beside the exe. The DLSS 5 dialog, the
  checks, runs and `Get-DLSS5.cmd` (started from Vice Deck) all use it;
- the default console;
- extra environment lines.

The table warns about:

- missing files;
- a cache folder inside a `.larp-root` tree, which the layer refuses;
- a VODKA source build without its shader-replace folder, or with the shader files of another
  folder (from 0.9.0 on, shader files and exe have to be from the same release);
- layers that share a cache.

One layer is the default. Each player can use another.

### The layer page

**Edit** opens the layer's page, with tabs. **Save** keeps the changes of every tab; **Cancel**
drops them.

- **Basics:** name, type, exe, cache folder, **the layer's own data folder** (empty =
  `layers\<layer>\data`), console, **the layer's own log file**, make default.
- **Files:** one table of every file the layer can use (Agility SDK, DLSS, Frame Warp, Streamline,
  FSR, XeSS, SDL, DLSS 5...): found or missing, whether it **comes from** the shared libraries, a
  folder of its own or beside the exe, and what the check says. **Check** on the Layers page and
  Tools → **Check layer files** show the same table without the choices. For each file:
  - **Where it is:** Automatic, or a folder you choose;
  - **How the layer gets it:** *Told where it is* (its variable, such as `LARP_DLSS_PATH`), or
    *Copied into* a folder beside the exe (such as `dlss\` for a layer with DLSS 5 built in)
    before each Play and Prepare. A different file already there is never overwritten: the row
    says so, and **Replace** moves the old one to `_to_delete` first;
  - **Find on this PC** (other layers' folders, NVIDIA's download folder, Downloads, the
    desktop; "the build Vice Deck knows" when its hash matches), **Import a file…**, **Get…**
    (the download script). Frame Warp's `nvngx_latewarp.dll` has its own row and
    `Get-FrameWarp.cmd`; turn Frame Warp on per profile with the `frame_warp` setting.
    On VODKA and Victory Suspect it is also linked into the DLSS folder of the run (`dlss5\` with
    DLSS 5 on) before each start, because NVIDIA's code looks for it only there.
  - **Use the shared one** / **Use the layer's own**: whether this file comes from the
    [shared libraries](#shared-libraries). The line at the top does it for every library.
  - The older folder fields (shader replace, DLSS, Streamline, SDL, DLSS 5) are folded at the
    bottom.
- **Launch options:** the named options as before, then:
  - **Options found in this layer:** **Look for options** reads the layer's own docs (Markdown
    tables such as larp-more-better's `docs\environment-variables.md`), its help (`--help`)
    and the names in its exe. Documented ones come first with their values and default; the
    others are marked "in the program". A value typed there is passed for every player on the
    layer. It is done once per exe build; **Look again** redoes it.
  - **Command line:** extra arguments for the layer (before `--`) and for the game (after it),
    the arguments the layer's help lists with **Add**, the command line as it stands, and **Show the full command**
    (see [Show command](#show-command)). `--execute`
    and `--console` are refused (Vice Deck sets them).
  - **From every layer:** the lines set under Options & paths, with a tick to leave one out for
    this layer.
  - **Advanced:** the extra environment lines.
  - A warning when the layer reads an `env.ini` beside its exe, whose values win over Vice Deck's.
- **Settings files:** whether the layer's own `settings.ini` is there (**Make it now** / **Make
  it again**), and the **other ini files** the layer wrote in its data folder (such as
  `7952987A\menu_style.ini`) with a field per key for this layer's value. Settings profiles have
  the same section. A value set is written into the player's copy before each Play and Prepare
  (profile over layer); a file with nothing set is left to the layer.
- **Prepare:** how ready the layer is for the selected player, the **Prepare** button, each single
  step with its own **Run**, and the **pipeline library**: how many of its pipelines this layer
  doesn't have yet, and **Copy in** (the next Prepare builds them).

### MiniXS, Darner, mandy, Victory Suspect and Victory

Each type names its own settings with its own prefix, and Vice Deck uses that prefix for
everything it sets (game, cache and data folders, DLSS, Streamline, SDL, FSR, mods off, the
launch options):

| Type | Exe | Prefix | Data when started on its own | Prepare runs |
| --- | --- | --- | --- | --- |
| VODKA, larp | `vodka.exe`, `larp.exe` | `LARP_` | `%LOCALAPPDATA%\larp\data` | the layer's own preparation (VODKA `prepare-shaders`, larp `LARP_PRELOAD`) |
| Tequila | `tequila.exe` | `LARP_` | `%LOCALAPPDATA%\larp\data` | `tequila.exe prepare-shaders`, like VODKA |
| MiniXS | `MiniXS.exe` | `LARP_` | `%LOCALAPPDATA%\victory\data` | `LARP_PRELOAD`, like larp |
| Darner | `darner.exe` | `DARNER_` | `%LOCALAPPDATA%\darner\data` | `darner.exe preload <game>` |
| mandy | `leonida.exe` | `LEONIDA_` | `%LOCALAPPDATA%\leonida\data` | `leonida.exe first-start <game>` (the required shader step) |
| Victory Suspect | `victory-suspect.exe` (`bogdy.exe` in its own builds) | `SUSPECT_` (`BOGDY_` before 1.1.0), some `VICTORY_` | `%LOCALAPPDATA%\VIctorySuspect\data` | `victory-suspect.exe prepare` |
| Victory | `victory.exe`, or one named after its build | `VICTORY_` | `%LOCALAPPDATA%\victory\data` | `preload`, in the builds that have it |

- All of them start the game with `run <game> --execute`, take the console the same way and keep
  saves in `<data folder>\7952987A\saves`, so players, the archive, backups and sync work the
  same for every type.
- Their launch options are only the ones the layer really has: resolution (Darner and mandy take
  the five sizes 3840x2160, 2560x1440, 1920x1080, 1664x936 and 1280x720), DLSS preset,
  MFG-Unlocker, the performance overlay (not mandy), tearing and GPU crash diagnostics. DLSS 5 is
  for VODKA, Tequila and larp only.
- **Tequila** is built on VODKA (0.5.2 on VODKA 0.8.1) and works the same way, with its own version
  numbers. It has no option for SDL3 off, presents in flight, async texture upload, geometry packing
  or three of the shader fixes. It adds recording threads, the weather fix, texture memory and raw
  shadows. Its shaders are the same for Series S and X, so they are prepared once for both. It is made for NVIDIA RTX
  cards only. Its own launcher (`tequila-launcher.exe`) keeps its own settings: Vice Deck runs
  `tequila.exe` directly.
- **Victory Suspect** keeps most of its settings in its F10 menu. Vice Deck passes the ones set in
  the launch options for that start only. Its picture presets set the resolution, the console and
  the matching settings together. **Quick** prepares the pipelines the game has drawn with,
  **Full** all of them. It prepares everything again when a setting that counts has changed.
- **Victory** starts with the values its own start script (`Play-VIctory.cmd`) uses; a value in that
  script or in **Extra environment** wins. Its F1 menu's settings are kept in each player's own
  folder. A build without a `preload` command has nothing to prepare, and Prepare says so.
- mandy's own launcher (`mandy-launcher.exe`) keeps its own settings and updates itself: Vice
  Deck runs `leonida.exe` directly and leaves the launcher alone.
- A layer's **Extra environment** lines are passed as written, so any of the layer's own
  settings can be set there with its own prefix.

**Import a zip…** takes a layer's release zip you downloaded, shows what is in it, and unpacks it
into a new folder: `imported-layers` in Vice Deck's data folder, or another you pick (remembered).
Then the form fills in as with **Detect from a folder…**. It never writes over a folder that is
there, and the zip stays where it is. A zip of the source code can't be imported.

**Detect from a folder…** searches the folder you pick, four levels down, for `larp.exe`,
`vodka.exe`, `tequila.exe`, `MiniXS.exe`, `victory-suspect.exe`, `victory.exe`, `darner.exe` and `leonida.exe`
(inside an older mandy checkout too, where it is built in `d3d12\target`), and fills in every field it can for each one. **Find
layers next to the launcher** looks in folders whose names start with larp, vodka, tequila, minixs,
darner, mandy, leonida or victory. Both also know the exes and folder names of types you added:

| Layout | Recognised by | Where the fields come from |
| --- | --- | --- |
| Source build | the exe in `<repo>\target\release` or another folder two down in `target`, or in `dist` | `<repo>\vodka-env.cmd` / `larp-env.cmd`, then `target\shader-replace`, `target\release\streamline`, `SDL3.dll` beside the exe |
| Portable export | the exe beside `<kind>-env.cmd` or `cache\` (what `export-portable.cmd` makes), in `<repo>\portable` or copied anywhere | its own env script, then `shader-replace\`, `streamline\`, `dlss\`, `cache\`, `SDL3.dll` beside the exe |
| Release download | the exe at the top of the folder or in its `bin` | files beside the exe, `game-dir.txt` in the folder |

- The env script's `set "NAME=value"` lines are read, with `%~dp0` and earlier variables
  expanded. The cache, shader-replace, DLSS, Streamline and SDL paths come from the script first.
- The console comes from `--console series-s` / `series-x` in the script.
- Other `LARP_*` / `VODKA_*` settings in the script (or the type's own prefix, such as
  `DARNER_*`), such as `LARP_RT` or
  `LARP_KEEP_GRAPHICS_PIPELINES`, go into **Extra environment**. Settings the launcher manages
  itself (game, data, bindings, and the path fields) are left out.
- DLSS falls back to a `dlss*` SDK folder next to the layers, for example
  `dlss-310.9.16\bin\x64`.
- A cache inside a folder holding `.larp-root` is refused by the layer, so in that case a
  `<layer>-cache` folder beside it is suggested instead.
- **Variables from other .cmd files.** Every `.cmd` and `.bat` in the layer's folder is read as text
  and never run. What it sets for the layer is listed under the form with the file's name, and
  nothing is used until you tick it. Lines that depend on something else (an `if`, a question, an
  argument) are listed as not understood. A preload script's own switch isn't offered.
- The type comes from the exe's name, the variable names inside it and the files around it. When
  they don't agree, the type is left for you to choose.
- If the script names a game folder and none is set yet, the form offers **Use it**.
- Under the form, each field says where its value came from, and anything to check is
  flagged ⚠.

Nothing is saved until you press **Save**.

### Adding a layer type

A layer Vice Deck doesn't know can be added with one file: put its `.json` in the `layer-types`
folder and press **Reload** on the Layers page. The page shows what a new or changed file adds and
which commands it can start, and says what is wrong with a file it can't use. The same way, a file
can change a type Vice Deck already has, such as when a new version of a layer moves its folders.
Every field is in [LAYER-TYPES.md](LAYER-TYPES.md). Only add files from people you trust.

## Options and paths

**Launcher options** (top of the page):

- **Show FPS and frame time while playing** (on by default): the run view shows the frame rate
  the layer reports in its log (`… fps, … ms/frame`, or the "times between presents" report).
- **Minimize while playing** (off by default): on Play the launcher minimizes and goes idle.
  The layer's output goes straight to the session log file; the launcher reads no lines, sends
  no progress and redraws nothing until the game exits. Then it comes back, says "Reading the
  session log…", and does everything it does after any session (errors, saves, settings, sync).
  Restoring the launcher's window during the game turns the live log on: it reads the log file
  every second and shows its newest lines, progress and FPS. Minimizing it again turns it off.
  Unticking **Live log** while the window is up keeps it off until you minimize and restore.
- **Checks before Play:** which [PC checks](#pc-checks) run when you press Play. All are on
  except the three that need administrator rights (pagefile, NVIDIA profile, GPU scheduling).
  A check that fails shows "Before you play", with its fix, **Play anyway** and **Cancel**.

**For every layer:** `NAME=value` lines passed to every layer, each with an on/off tick, such as
`LARP_OWNED=1` or `LARP_RT=HARDWARE`. A layer's own lines and launch options win over them; on a
layer with another prefix (Darner, mandy) a `LARP_` name is passed with that prefix. A layer can
leave a line out on its Launch options tab.

**Paths:**

- **Game folder:** where `game_scarlett_master.exe` is.
- **Players folder:** `.\players` by default.
- **Backups kept per player:** 60 by default.
- **Save-manager folder:** used to import its library, and as the destination for players with
  **Save manager** ticked on Play.
- **Theme**.
- **Import into <selected player>:**
  - **larp's default folder** or **Choose a saves folder…** copies a saves folder in. You can
    pick the `saves` folder itself, or the `7952987A`, data or portable folder that holds it. It never moves it, and follows a junction. The player's current saves are
    zipped, archived and moved to `_to_delete` first.
  - **Import library** copies `saves.ps1` library entries. Saves already present are skipped
    by hash, and `saves.ps1` keeps working on its own copy.
- **Sync between PCs:** see below.

## Tools

These run for the selected player with its layer:

- **Prepare:** the same button as on Play. See [Prepare](#prepare). While it runs, or after a step
  on its own, the Running page shows what was done: "Shader preparation finished: done / total ·
  cached · newly translated · pipelines · skipped". If the layer retired replacement shaders from
  the shader-replace folder (a pack from another version), that is counted and shown too.
- **Show active paths:** the layer's `config` command.
- **Mods…:** see [Mods](#mods).
- **Open data / cache folder**, **Open launcher logs**.
- **PC checks** and **Layer files**: below.
- **Downloads:** every `.cmd` script in the launcher's `scripts` folder, read each time the
  page opens, with what each one says it does and a **Run** button. See
  [Running a download script](#running-a-download-script).
- **Shared libraries:** see [Shared libraries](#shared-libraries).
- **NVIDIA shader cache** and **Moved, not deleted**: see below.
- **Pipeline library:** how many pipelines it holds and which layers added them. It fills by
  itself after every game and Prepare on VODKA, larp, larp-more-better and MiniXS (the lists in
  `<cache>\pipelines\`, never the compiled pipelines). **Collect from every layer now** fills it
  from every layer at once. A new layer is offered the library when it is added.
- **Make a portable copy…:** a folder with Vice Deck, the layers you tick (each with its shaders
  and pipeline lists, its whole cache or no cache), the pipeline library and the profiles;
  players and their saves only if ticked. `config.json` there points inside the folder; on the
  other PC start `vice-deck.exe` there and choose the game folder. Nothing is overwritten.

### NVIDIA shader cache

NVIDIA keeps the shaders every program compiles in one folder,
`%LOCALAPPDATA%\NVIDIA\DXCache`. Each program's files start with the same four characters
(`408d…`, `0002…`), but the driver doesn't say which program that is. So before every run Vice
Deck lists that folder, and after the run it notes which of those four-character groups the
layer wrote, in `dxcache.json` in its own folder.

**Show** lists every group with its files, size and last write, and the layers seen writing it.
Tick the groups to clear (for example Darner's, mandy's and MiniXS's) and press **Move the chosen
files out**: they are moved to `%LOCALAPPDATA%\NVIDIA\_to_delete\DXCache-<time>\` (the same
drive, so nothing is copied), and the other groups, such as VODKA's, stay. Nothing is deleted:
empty that folder when you no longer need the files (next section). A layer compiles the moved shaders
again the next time it runs. It is refused while a game runs.

- A layer shows up here only after it has run once from Vice Deck (Play or Prepare). A group nobody was seen writing is another program, or a run from outside Vice Deck.
- Layers whose exes share a name may share a group (the driver groups by program), so two VODKA
  builds can show up in the same group.

### Moved, not deleted

Vice Deck never deletes a file on its own: it moves it to a `_to_delete` folder, where it still
takes up room. **Show** lists those folders with their size and what is in them:

| Folder | What ends up there | Emptied from here |
|---|---|---|
| Vice Deck's folder | deleted players and profiles, replaced saves folders, removed mods and libraries | Yes |
| Beside the program | older versions, after an update (when the data folder is elsewhere) | Yes |
| NVIDIA shader cache files | what you moved out of the shader cache | Yes |
| Copies of larp's own saves | what was in larp's save folder before a player was copied there | No, **Open folder** only |
| Older saves in the sync folder | snapshots beyond the newest 30 | No, **Open folder** only |

**Empty…** lists everything that will go, marks what holds saves, and asks first. This is the one
place where Vice Deck erases files for good: they don't go to the Recycle Bin. Only what was in
that list is erased, a link to another folder is removed without touching that folder, and it is
refused while a game or a preparation runs.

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
| Shader replacements | the layer's shader-replace folder exists, isn't empty, and isn't a Victory pack (`.shader-pack-version`) | none |
| Controller remappers | DS4Windows, DSX, reWASD, x360ce, JoyToKey, AntiMicroX running | none |
| Overlays | RivaTuner / MSI Afterburner running | none |
| Memory and disk | RAM (16 GB or more), free space on the shader cache drive (20 GB) | none |
| Layer files | the required runtime files; see below | none |

Checks marked *admin* need administrator rights to fix (and larp's profile command needs them
to check). They are off before Play by default. When you add a layer, the launcher offers to
run them once. Their fix buttons ask Windows for administrator rights (the UAC prompt); the launcher
itself never runs as administrator. If the prompt is declined or the change fails, the result
says which, and `logs\launcher.log` keeps a line for every fix tried.

## Shared libraries

DLSS, Streamline, FSR, XeSS, SDL3, the Agility SDK and the other files most layers need can be
kept once, in one folder, instead of in every layer's folder. **Tools → Shared libraries** lists
each one with its version, state, size and the layers that use it.

- **The folder** is `libraries\` in the launcher's data folder: beside `vice-deck.exe` in portable
  mode, else in `%APPDATA%\playthrough-launcher`. **Change…** (there or under Options & paths)
  picks another, and can copy what is there; the old folder stays as it is.
- **A layer you already had keeps its own files** until you press **Use shared libraries**, for
  that layer or for every layer. **Use its own files** goes back. A new layer uses the shared ones
  from the start. The layer's own files stay, so this frees no space by itself: see
  [Free up space](#free-up-space).
- **Direct3D 12** has to be in the layer's own folder. A layer that has none there, and a cache made
  without it, doesn't get it from **Use shared libraries**: it would then make most of its pipelines
  again. Its row on the **Files** tab can still add it.
- A library that the **Files** tab copies beside the exe is read from the shared folder instead
  while it is shared.
- **Get the missing ones…** runs a download script, after the same question as every other one.
  **Look on this PC…** copies files other layers or Downloads already have. **Add files…** takes
  files you pick. Only files whose SHA-256 Vice Deck knows are taken.
- **Check every file** reads each one again. A wrong or missing file is never used: the layer then
  takes its own, as before. **Repair** moves the wrong file to `_to_delete` and brings back a good
  one. **Remove unused…** moves libraries no layer uses to `_to_delete`.
- Most layers are told where the folder is. A file that has to be beside the layer's exe (the
  Agility SDK) is put there at the next start: as a link that takes no space when both are on one
  drive, else as a copy. A different file already there is left alone until you press **Replace**.
- Layers that need different versions each get theirs: versions are kept side by side.
- What you set yourself still wins: a launch option, a line in the layer's extra environment or
  under every layer.
- ReShade and RenoDX aren't shared: they stay in the DLSS 5 folder and the ReShade profiles.
- **Make a portable copy…** takes along the libraries of the layers you tick, from wherever the
  libraries folder is, into `libraries\` in the copy. Each file is checked there. A library that
  is missing or damaged here is named before you copy. If you move a portable Vice Deck by hand,
  the libraries move with it unless you picked a folder outside it.

### Free up space

Once a layer uses the shared libraries, its own copies only take up room. **Tools → Shared
libraries → Free up space…** lists them by layer and library, with the size and each file's
path. Untick what should stay, press **Move to the Recycle Bin…** and confirm. The space is free
once you empty the Recycle Bin.

- Only exact copies are listed: the SHA-256 is the same as the shared file's, and both are read
  again just before a file goes. Nothing is listed while the shared copy is missing or damaged.
- A layer that still reads its own files is named with the size, and keeps them. Press **Use
  shared libraries** for it first.
- A file stays when another layer reads it, when a line in the layer's extra environment, in its
  `env.ini` or under every layer names it or its library, and in the DLSS 5, mods and cache
  folders. So do the files of a layer whose type Vice Deck doesn't know.
- The Agility SDK has to be in the layer's folder: a link to the shared file takes its place. On
  another drive than the libraries folder it stays, because a copy would free nothing.
- A copy in a folder you chose for a layer, outside every layer's own folder, starts unticked:
  other programs or scripts may use it.
- A file goes only where Windows has a Recycle Bin. On a network drive it stays, and Vice Deck
  says so. It is refused while a game or a preparation runs.
- **To go back,** restore the files from the Recycle Bin. Until then a layer started without Vice
  Deck, or set back to **Use its own files**, doesn't find them. Get them again under
  [Layer files](#layer-files-and-download-scripts) if the Recycle Bin is empty.

## Layer files and download scripts

Tools → **Check layer files** (and the dialog after adding a layer, or **Check** on the
Layers page) looks for each runtime beside the layer's exe, or in the layer's own DLSS /
Streamline / SDL folder when set, and compares each file's SHA-256 with the published one:

- **✓ Verified**; **ℹ Present but another version** (fine if it works); **⚠ Incomplete**;
  **✗ Missing** for the required Agility SDK; **ℹ Not installed** for the optional ones.
- The game files and the shader-replace folder are checked here too.

The launcher downloads nothing. The release has a `scripts` folder; each `.cmd` takes the
layer's folder (or asks for it), downloads from the publisher, checks the archive's and each
file's SHA-256 (and the signer for MFG-Unlocker), and never deletes: a different existing file
is renamed `<name>.old-<time>`. For a missing component, **Run** starts its script and
**Copy command** copies the exact command line.

### Running a download script

Everywhere a script can be run from (Tools → Downloads, the layer files list, the DLSS 5
dialog), the same dialog opens first. It shows the script's full path, the exact command Vice
Deck will run (`cmd.exe /c "<script>" "<layer folder>"`) and the folder it runs in, and says
that the script will access the internet. Nothing runs until you press **Run script**. The
script opens in a console window of its own, so you can watch it and close it at the end;
when that window closes, Vice Deck says whether the script succeeded and checks the files again.

Only a `.cmd` file that is in the `scripts` folder can be run, and an argument can't hold
quotes, `%`, `!`, `^` or line breaks. Vice Deck's own code has no network access at all:
`scripts\check-no-network.cjs` fails the build if any network call or network library appears
in its source or dependencies.

| Script | Gets | Into |
|---|---|---|
| `Get-Recommended.cmd` | Agility SDK, DLSS, Streamline, SDL3 | (each below) |
| `Get-All.cmd` | everything below | |
| `Get-D3D12.cmd` | Microsoft Direct3D 12 Agility SDK 1.620.2 (required) | `D3D12\` |
| `Get-D3D12-1.614.1.cmd` | the Agility SDK version Darner needs (required there) | `D3D12\` |
| `Get-Library.cmd` | the libraries Vice Deck asks for (it fills in which and where) | the shared libraries' folder |
| `Get-DLSS.cmd` | NVIDIA DLSS 310.9.16 and Ray Reconstruction | `dlss\` |
| `Get-Streamline.cmd` | NVIDIA Streamline 2.14.16 (Frame Generation, Reflex) | `streamline\` |
| `Get-MFG-Unlocker.cmd` | Universal MFG-Unlocker 1.7.3 | `mfg\` |
| `Get-DLSS5.cmd` | DLSS 5 (experimental, never part of Get-All): DLSS 310.9.16, ReShade add-on build, RenoDX DLSS 5 add-on, the model for your card. See [DLSS 5](#dlss-5) | `dlss5\`, or the layer's **DLSS 5 / ReShade folder** |
| `Get-FSR.cmd` | AMD FidelityFX SDK 2.4.0 | `fsr\` |
| `Get-XeSS.cmd` | Intel XeSS SDK 3.0.2 (VODKA) | `xess\` |
| `Get-SDL3.cmd` | SDL3 3.4.20 (controllers) | beside the exe |
| `Check-Runtimes.cmd` | downloads nothing; lists what is there and missing | |

All of them run `get-runtimes.ps1` with the list in `runtimes.json` (URLs and hashes). When
`fsr\` or `xess\` beside the exe holds the files, the launcher sets `LARP_FSR_PATH` /
`LARP_XESS_PATH` for you.

## Launch options

Named options per layer type. Each sets an
environment variable or adds a game argument after `--`:

- VODKA: Resolution (`LARP_RESOLUTION`; VODKA takes it at launch only; 13 more sizes from 0.9.0), Ultrawide, DLSS preset (`LARP_DLSS_PRESET`),
  MFG-Unlocker (`LARP_MFG_UNLOCKER` = `mfg\MFGUnlocker.dll` beside the layer), Ray
  tracing (`LARP_RT`), Performance overlay (`LARP_PERF_OVERLAY`), Pipeline banner, V-sync,
  Tearing, Intro movies (`-skipToIIS`), GPU crash diagnostics (`LARP_D3D12_DRED`).
  Rain fix (`LARP_RAIN_FIX`: on by itself from 0.9.0, where only Off is passed) and, under
  Advanced, DLSS INT8 for RTX 20 and 30 cards (`LARP_DLSS_INT8`; suggested on Play when Ray
  Reconstruction is on with such a card). From 0.9.0: Black bars in cutscenes
  (`LARP_NO_LETTERBOX`), Smooth frame pacing (`LARP_FRAME_PACING`), Full-detail reflections
  (`LARP_FULL_REFLECTIONS`) and Less yellow cast (`LARP_COLOR_FILTER`). The last three are
  settings too: set as a launch option, they can't be changed in F10. If the NVIDIA driver crashes
  while it recompiles shaders in the background, try Advanced → **Driver's background shader work**
  → Stopped (`LARP_D3D12_BG_MODE=no-work`, 0.8.0 and later). It needs Windows Developer Mode
  (Settings → System → For developers).
- An option that isn't set shows what the layer does then, where that is known ("On by
  default"). Nothing is passed for it. A layer is offered the choices of its own version.
- Tequila: VODKA's, but for the ones it doesn't have, and four of its own (see **Layers**).
- larp: the ones larp knows (Resolution, DLSS preset, MFG-Unlocker, Ray tracing, Performance
  overlay, Tearing, GPU crash diagnostics).
- larp-more-better: larp's but for Ray tracing, and from 0.8.1 Beer RR (`LARP_RR_RAW=1` and
  `LARP_RR_RAW_TITLE=beer`; it needs `upscaler = dlss-rr`) and RT Ultra (`LARP_RT_ULTRA`). The PS5 Pro
  preset turns both on for 0.8.1 and later, without Beer RR's water and glass guides
  (`LARP_RR_RAW_GUIDES=off`): with them the game often crashes. Reflections on water and glass may
  look worse. To have them back, set **Beer RR water and glass guides** to On for the player, the
  profile or the layer; that wins over the preset. If you chose PS5 Pro before this change, press it
  once more. Choose Beer RR here, not in F10: larp-more-better keeps that
  switch only in an `lmb.toml`, and a start with one ignores `settings.ini` and `bindings.ini`, so
  Vice Deck doesn't use it.

Launch options are always passed as launch variables, never written into `settings.ini`, even
on a layer that also has the setting there (larp 1.3's Resolution: the variable then wins
over F10 for that run). They are passed even when the layer may not support them:

- a value the layer's list doesn't have is passed as it is;
- an option the layer doesn't list at all (a profile's Ray tracing on Darner, say) is passed
  under that layer's own prefix (`DARNER_RT`), with the value another layer type gives it.

A layer's options start at **Layer default** (nothing set). A player's start at **The
layer's (…)**, showing what that is. A player's choice wins over the layer's. The values
are set only for that launch: the warm-cache identity changes only if a value does.

## Mods

Where each layer finds mods (read from their source, and checked with a test mod in VODKA
0.7.0):

| Layer | Folders, in order | Off |
|---|---|---|
| VODKA | `LARP_MODS_DIR` when set, then `mods\` beside `vodka.exe` (from 0.9.0 the launch option Mods beside the layer can skip that one) | `LARP_NO_MODS=1` |
| Tequila | `LARP_MODS_DIR` when set, then `mods\` beside `tequila.exe` | `LARP_NO_MODS=1` |
| larp | `<larp root>\mods`, `mods\` beside `larp.exe`, `%LOCALAPPDATA%\larp\mods` | `LARP_NO_MODS=1` |

- Every `.dll` and `.asi` that is on loads before the game starts. A name already loaded from
  an earlier folder is skipped. A file ending in `.disabled` (or `.off`) is skipped.
- `.asi` files beside `ViceHook.dll` are left to ViceHook, which loads them itself.
- **VISE** is separate. It sits beside the exe (`vise_core.dll` and an `xinput1_4.dll` proxy)
  and Windows loads it, so *Mods: None* does not stop it. When it's there, the Mods window has a
  **VISE** switch, which renames `xinput1_4.dll` to `.off` as VODKA's own launcher does. Its
  plugins and Luau scripts stay in VISE's own folders.
- A layer whose **Extra environment** has `LARP_NO_MODS=1` loads no mods at all, whatever a
  player chooses. The Layers page warns about it, the Mods window says so, and DLSS 5 refuses
  to start on it.

- **Play panel → Mods**: *the layer's mods folder* (default), *this player's own folder,
  then the layer's* (VODKA: the launcher sets `LARP_MODS_DIR` to `players\<id>\mods`), or
  *None* (`LARP_NO_MODS=1`).
- **Manage…** (beside Mods in the Play panel, or Tools → Mods…): both folders, plus the other
  folders larp reads, for reference. Tick to turn a file on or off (adds or removes `.disabled`),
  **Add files…**, **Remove** (to `_to_delete`), **Open folder**. Not while a layer runs.
- **ReShade / RenoDX… (experimental):** copies `ReShade64.dll` and any `.addon64` (RenoDX) into
  the folder and starts a `ReShade.ini` there. The layer loads ReShade like any mod; whether it
  hooks Direct3D 12 in time depends on the layer. Remove it if the game doesn't start.

## DLSS 5

VODKA has a DLSS 5 of its own (Neural Rendering), without ReShade. **Tools → DLSS 5** shows its
settings for the player at the bottom: on or off, resolution, and from 0.9.0 passes, style,
strength, detail, local tone, skin detail, auto mask and preset, with the video memory it is
reckoned to take (the sum VODKA's launcher uses). Use that one or the ReShade one below, not both.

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
layer's normal DLSS folder, and moves the DLSS 5 folder to `_to_delete`.

**Turn it on** with **DLSS 5 / ReShade**: for one player on the Play panel (or in Tools → DLSS
5…), or for everyone on a profile in the profile. Off changes nothing. On, at each Play:

- `LARP_DLSS_PATH` points at `dlss5\`, so DLSS and the model come from there. Streamline
  (frame generation, Reflex) still comes from `streamline\`.
- VODKA loads ReShade from `dlss5\reshade\` through `LARP_MODS_DIR`; the layer's `mods\`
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
asks for NVIDIA driver 615.00 or newer.

**The look.** No ReShade shader or preset is needed: the add-on is the effect. It starts on, at
its built-in default (Strength 1, Style "Model A", the runtime's own choice), which is the look
NVIDIA's model is meant to give. In its panel:

- **Strength** steers how far the model goes; **Style** picks one of the model's three styles
  (earlier versions called them Default, Natural and Cinematic).
- **Preset** saves Strength, Style and the Look card under a name, for every game.
- Its status card says whether neural rendering is running. If it says the title "drives DLSS
  through Streamline", set `EnableHooks=1` under `[RenoDX.DLSS5]` in `dlss5\reshade\ReShade.ini`
  and start again (VODKA calls DLSS directly, so the default, 2, should be right).

What was tested (VODKA 0.7.0, RTX 5070 Ti, driver 617.42): ReShade loads, the add-on loads and
pre-loads the model at device start. At the intro and menus no DLSS frame reached it in four
minutes, so whether it changes the picture in gameplay is still to be seen. If the game doesn't
start or DLSS 5 doesn't show, turn it off.

The model and the add-on are a leaked, closed-source build passed around by the community; the
script pins exactly which files it accepts, but nobody can vouch for what's in them.

## Troubleshooting

This lists the known problems, with a search box:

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
first, and the crash record itself is shown under it. The list is part of the program and comes
up to date with each version.

---

## Sync between PCs

Sync is **optional and off** until you choose a sync folder.

**What syncs:**
- Only the **game saves** of the players you share sync.
- Each player is shared on its own.
- Settings, profiles, overrides, bindings, backups, layers and paths stay on each PC.
- The archive isn't copied, but each PC adds the saves it receives to its own archive, so both
  archives end up holding every save.

### Turning it on

1. On each PC, go to **Options & paths → Sync between PCs**:
   - Choose a folder both PCs can see, for example a folder inside Dropbox or Google Drive, or
     a mapped network drive.
   - Give **This PC's name** something you'll recognise, such as "Main PC" or "Laptop".
   - Press **Save**.
2. On the PC that has the saves, open the player's **⋯ → Share this player**. Its current
   saves are sent.
3. On the other PC, go to **Options & paths → Shared players in the sync folder**.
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
  6. Exchanges the player's **save library** (see below).
- **On exit:** the saves are sent as a new **snapshot**, the save library is exchanged, and the
  lock is removed.
  - If no saves changed, the session is still recorded in the history.
  - If the folder can't be reached at that moment, the snapshot waits on this PC and the lock
    stays. The other PC can't start this player until the snapshot is sent, either at the next
    launch or with **Sync now**.
- **When the launcher starts:** it sends anything left from an earlier run and clears this
  PC's leftover lock, as long as no game is running.
- **The save library** (every save the player's archive holds, not just what's in the slots)
  is shared too, as a union: each PC adds the saves the other hasn't got, by save hash, and
  nothing in it is ever changed or removed. It's exchanged on Play (under the lock), on exit
  (before the lock is released), and with **Sync now**; while another PC is playing, Sync now
  only brings saves in. **Share** sends the whole library; **Join** brings the shared one in, and
  this PC's own goes out after its first session. A library save still arriving through the
  cloud app (a file missing, or its data not matching its hash) waits for the next exchange.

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
- **Turn sync off** under Options & paths turns it off for the whole PC. Shared players then can't start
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
    library\<saved time>_<slot>_<hash>\
                             one save of the player's library, as in players\<id>\library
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
- **The log.** Everything sync does is written to `logs\sync.log`. **Options & paths →
  Open sync log**
  opens it.

---

## Testing sync on a second PC

1. **Make the package.** On this PC, run `scripts\make-release.ps1`, as described under
   [Making a release](DEVELOPING.md#making-a-release).
2. **Copy it over.** Copy the zip from `dist-release\` to the other PC and unzip it anywhere,
   for example `D:\vice-deck`. It contains `portable.flag`, so all its data stays in
   that folder. Nothing from this PC comes with it.
3. **Set up the other PC.** Do the [First setup](#first-setup) steps there: layers, game
   folder. Then set the sync folder and a PC name under **Options & paths**.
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

## Safety rules the launcher follows

- It never deletes a save, a player, a backup or a snapshot. Removals move to `_to_delete`,
  pruned backups go to `backups\_pruned`, and old snapshots go to the sync folder's
  `_to_delete`. Only **Empty…** under Tools erases anything, after showing the list and asking,
  and never the folders with copies of larp's saves or sync snapshots.
- **Free up space** moves only exact copies of shared libraries that no layer reads, to the Recycle
  Bin, after showing the list and asking.
- It never writes saves while a layer is running, whether or not the launcher started it.
- It never changes `%LOCALAPPDATA%\larp\data`, except for a player with **Keep larp's own save
  folder in step** turned on: then the player's saves are copied there after each session, and
  what was there moves to `%LOCALAPPDATA%\larp\_to_delete` first.
- It never opens a network connection. The download scripts are separate and only run when you
  run them.
- Mods are turned off by renaming, and removed to `_to_delete`.
- Windows settings change only from a fix button, administrator ones after a prompt.
