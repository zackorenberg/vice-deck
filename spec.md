# Vice Deck: layer pages, files, preload choices and performance (spec)

Branch `feature/layer-pages`, from `feature/vodka-0.8.0` (1.0.0-rc.3a1). Version `1.0.0-rc.4a1`
(alpha: a testing build, no release, no tag, no zip).

This spec covers the eleven features in Zac's notes. They are not built as written one by one:
most of them are about *one layer*, so they are gathered into one place, a **layer page**, and the
rest go where a beginner already looks.

---

## 1. The idea: three places, one rule each

The launcher already has too many controls on some screens (the Play panel has nine rows). Adding
eleven features as eleven new buttons would bury the Play button. So every new thing goes into one
of three places, by a rule that is easy to guess:

| Place | Rule | What lands there |
| --- | --- | --- |
| **Play** | What you need *every time* you play | Only the Preload button gets a small ▾ menu. Nothing else is added. |
| **The layer's page** (Layers → click a layer) | Everything about *one layer*: its files, its options, its settings files, its preload | Features 1, 2, 3, 5, 6, 9, 10, 11 |
| **Options & paths** | Things for *every layer at once* | Feature 8 |
| **Tools** | One-off jobs you do now and then | Features 7 and 10 (the library itself) |

And one more rule for performance (feature 4): **it shows up after the game closes**, next to the
frame rate the launcher already shows, with a **Details…** button. Nobody has to go looking for it.

A person who never opens a layer's page still gets the benefit of most features, because their
defaults are automatic: the settings list is made by the first Preload, frame warp and other files
are found by themselves, pipelines from other layers are offered when a layer is added, and the
frame-rate details appear by themselves.

### What a beginner sees

- **Play** looks the same, except **Preload** has a ▾ beside it. Pressing **Preload** does the
  recommended thing for that layer. The ▾ lists the other choices, each with one sentence that says
  what it does and roughly how long it takes.
- **Layers** shows one line per layer with a plain status: "Ready", "Needs its first Preload",
  "Files missing: DLSS". Clicking the line (or **Open**) opens the layer's page.
- **After a game** the Last run panel shows the frame rate as before, now for every layer (larp-more-
  better too), with **Details…** for charts.

Everything else is one click deeper and is never needed to play.

---

## 2. The layer page

Today a layer is edited in one long form under the table (17 fields). It becomes a page with tabs.
Each tab starts with one sentence that says what it is for, and every control has its explanation
under it, as the rest of the launcher already does. The **Save** button stays at the bottom of every
tab and saves all tabs at once; **Cancel** drops every change.

```
 Layers › VODKA 0.8.0                                   [ Folder ] [ Check ] [ Remove ]
 ┌───────┬───────┬────────────────┬────────────────┬──────────────────────┐
 │Basics │ Files │ Launch options │ Settings files │ Preload & pipelines  │
 └───────┴───────┴────────────────┴────────────────┴──────────────────────┘
   ... the tab ...
                                                              [ Cancel ] [ Save ]
```

Tabs:

| Tab | Holds | New? |
| --- | --- | --- |
| **Basics** | Name, kind, exe, cache folder, **the layer's own data folder** (new, feature 1), console, make default, what Detect found | Moved from the form, one field added |
| **Files** | Every runtime the layer can use (Agility SDK, DLSS, Ray Reconstruction, DLSS 5, **Frame Warp**, Streamline, FSR, XeSS, SDL, MFG): found or missing, where, and **where the layer gets it from** | Features 5, 6; replaces the DLSS / Streamline / SDL / DLSS 5 path fields |
| **Launch options** | The named options (as today), then **options found in this layer** (feature 2), **command-line arguments** (feature 3), **settings for every layer** with an off switch for this layer (feature 8), and the old Extra environment box, folded under "Advanced" | Features 2, 3, 8 |
| **Settings files** | The layer's own `settings.ini` (made by the layer itself, never changed) and the **other ini files** the layer makes, with values for this layer | Features 1, 9 |
| **Preload & pipelines** | Which preload the Preload button does for this layer, and the **pipeline library**: how many known pipelines this layer has, and **Copy in** from the library | Features 10, 11 |

Why tabs rather than one long page: a beginner who opens a layer to fix "DLSS missing" sees the
Files tab only; nothing about command lines or ini files is in the way. Why tabs rather than more
dialogs: everything about a layer is in one place, and "where is that setting?" always has the same
answer: on the layer's page.

---

## 3. Feature by feature

### 3.1 The layer's own settings.ini (feature 1)

**What it does.** Each layer gets **its own data folder** (like its own cache folder):
`layers\<layer id>\data\` inside Vice Deck's folder, shown on the Basics tab and changeable there.
No saves are ever kept there: players keep their saves in their own folders as today.

When the layer has no `settings.ini` of its own yet, **the next Preload makes one first**:

1. Vice Deck starts the layer the same way as Play, but pointed at the layer's own data folder, and
   writes nothing into it.
2. As soon as the layer has written its `settings.ini` (with all its comments: labels, values, what
   overrides each key) and the file has stopped changing for three seconds, Vice Deck closes the
   game. This takes seconds, at most three minutes.
3. The settings list (the schema) is read from that file. The file is never changed by Vice Deck.
4. Then the Preload that was asked for runs as usual, with the player's settings.

The Running screen says "Reading this layer's settings list (the game opens for a moment)". The
Settings files tab has **Make it now** (and **Make it again**, which moves the old one to
`_to_delete` first) for anyone who wants it without a preload.

The Layers table says "Settings list: from the layer's own file" when it has one, else "Needs its
first Preload". Picking a file by hand (the current way) still works for layers that can't start.

**Why this way.** The settings list must come from the layer's untouched file (Zac's rule from
rc.3), and the only untouched file is one the layer writes into an empty folder. A player's own
folder isn't empty and Vice Deck writes its `settings.ini` before every run, so it can't be the
source. A full preload in the layer's folder would warm pipelines with default settings instead of
the player's, so the layer's folder is only used for the few seconds the file takes.

### 3.2 Finding the options a layer has (feature 2)

**Research.** Layers don't publish one list. Four sources exist, each partial:

| Source | What it gives | Checked on |
| --- | --- | --- |
| `layer_kinds.json` (ours) | Labels, choices, explanations, for the options we know | every kind |
| The layer's own docs: Markdown tables in its folder, such as larp-more-better's `docs/environment-variables.md` (127 variables with values, default and description) | Names, values, defaults, descriptions | larp-more-better, Darner's docs |
| `<exe> run --help` and the preload / prepare commands' `--help` (clap) | Command-line flags with their help text, such as `--stream-budget <MB>`, `--card-budget <MB>`, `--strict` (VODKA 0.8.0), `--used` / `--all` (Darner's preload) | VODKA 0.8.0, larp 1.3, Darner |
| The names in the exe itself: every `LARP_...` (or the kind's prefix) text in the program | Every variable the program reads, names only, with some noise | VODKA 0.8.0: 393 names |

**What it does.** On the Launch options tab, **Options found in this layer** lists everything the
layer has that isn't already a named option above it, merged from the last three sources, each with
a small tag saying where it came from ("documented", "in the program"). There's a search box. Each
row has a text field; a value typed there is passed for every player on this layer (it is a layer
default, like the named options). Documented ones show their description and default; the bare
names say "Found in the program, not documented: set it only if you know what it does."

The search runs once per exe, in the background, and is kept by the exe's SHA-256 (like the
settings lists), so it costs nothing later. **Look again** redoes it.

**Why this way.** The exe scan alone finds everything but explains nothing; the docs explain but
miss things; the help only covers flags. Merged and labelled by source, a beginner sees explained
options first, and nothing is hidden from someone who needs a bare variable. Nothing is set unless
someone types a value, so a wrong guess from the scan can't change a run.

### 3.3 Command-line arguments per layer (feature 3)

On the Launch options tab, folded under **Command line**:

- **Extra arguments for the layer** (after `run <game> --execute`, before `--`), for example
  `--stream-budget 6000`.
- **Extra arguments for the game** (after `--`).
- Under them, the flags the layer's own help lists (from 3.2), each with its explanation and an
  **Add** button that puts it in the box.
- The full command line Play will run is shown under the boxes, updated as you type.

They apply to Play and to the preloads that start the game. They are layer-wide (every player on
the layer). The flags Vice Deck sets itself (`--execute`, `--console`) are refused there, with a
note pointing at the Console choice.

**Why.** Arguments belong to a layer build (a flag exists in one version and not another), so the
layer's page is the natural home, and showing the final command line makes it obvious what a flag
does to the run.

### 3.4 Logs and frame-rate statistics (feature 4)

**Why larp-more-better showed no frame rate.** Its "times between presents" report has no
`total interval … us` at the end (VODKA's has), and the end-of-run figures were only read from that
form. Checked on Zac's run of 2026-12-17 (`run-20261217-114533.log`: 587 reports, none with a total
interval). The report is now read without it: the window's length is taken from the matching
`fps, ms/frame` line (frames ÷ fps), or from the time between reports.

**More from the same lines.** Each five-second report line also says `… draws/frame`,
`… ms preparing`, and `(N being made)` pipelines. These are kept per report, so after a game the
launcher can say, from the run itself:

- FPS over the session (a line chart), with pipelines being made shaded underneath;
- **FPS against draws per frame**: a scatter chart, plus a short table in bands of draws per frame
  (0–1000, 1000–2000, …) with the median FPS in each band. A one-line reading says how strongly
  the frame rate follows the draw count ("FPS drops about 6 for every 1,000 more draws per frame").
- FPS against time spent preparing a frame (CPU side) and pipelines being made (stutter source);
- the slowest moments: the five reports with the lowest 1 % FPS, with their time in the session.

All of it is in a **Details…** dialog beside the Frame rate panel after a game, and in a
**Performance** list per player (Saves → a fourth tab, **Sessions**), which shows every past
session's average, 1 % low, and layer, so two layers can be compared on the same save. The numbers
are written beside each session's log (`run-<time>.perf.json`), so old sessions keep their details.

**Other log files.** A layer that writes its own log file (the `LARP_LOG_FILE` variable exists in
VODKA) is read too when the session's own log has no frame lines: Basics → **The layer's own log**
(empty = the session log only).

**Why this way.** The details are about one run, so they belong to the run's panel; the history is
about a player's sessions, so it belongs beside their saves. Charts are drawn by Vice Deck itself
(simple SVG), so nothing is downloaded.

### 3.5 Where each layer's files go (feature 5)

**Research.** Layers look for the same files in different places. The case Zac named: a layer with
DLSS 5 built in (VODKA 0.8.0's neural rendering, the `vodka-v0.7.0-dlss5-framewarp` build) loads
`nvngx_dlssnr.dll` from its **DLSS folder** (`dlss\`), while Vice Deck's DLSS 5 switch keeps the
model in its own `dlss5\` folder for the ReShade route.

**What it does.** The Files tab lists every runtime with one row each:

```
 DLSS 5 model        ✓ dlss5\nvngx_dlssnr.dll (RTX 50 build)
   Where the layer gets it:  [ Its own DLSS 5 folder, switched per player (ReShade)      ▾ ]
                             [ Copied into the layer's DLSS folder (DLSS 5 built in)    ]
   [ Choose folder… ] [ Find on this PC ] [ Get… ]
```

For each runtime there are two choices:

- **Where it is**: Automatic (the usual folder beside the exe, as today) or a folder you choose.
- **How the layer gets it**: *Told where it is* (Vice Deck sets the layer's variable, such as
  `LARP_DLSS_PATH`; the default where the layer has one), or *Copied where the layer looks* (before
  each Play or Preload, the files missing there are copied into a folder beside the exe, such as
  `dlss\`). A different file already there is never overwritten: the row says so, and **Replace**
  moves the old one to `_to_delete` first.

The download scripts (**Get…**) install into the folder the row names, so a choice made here is
followed everywhere: the file check, the scripts, Play.

**Why.** One table that says, for each file, "found here, and this is how the layer gets it" answers
both "why doesn't DLSS 5 work on this build?" and "where do I put this?" without knowing variable
names. Copying is opt-in per layer, so Zac's rule stands: DLSS 5 never replaces the normal DLSS
files unless that layer is set to want it.

### 3.6 Frame Warp (feature 6)

**Research.** VODKA has NVIDIA Reflex 2 Frame Warp since 0.7.5. It needs `nvngx_latewarp.dll`
(NVIDIA-signed, 310.7) and looks for it in `LARP_LATEWARP_PATH`, `LARP_DLSS_PATH`,
`LARP_STREAMLINE_DIR`, beside the exe, `dlss\`, `streamline\`, then NVIDIA's own download folder
`C:\ProgramData\NVIDIA\NGX\models\latewarp`. It is turned on with `frame_warp = on` in settings.ini,
and tuned with `LARP_FRAME_WARP_*` variables. VODKA's runtime list pins the file at SHA-256
`4cd075c1…893d2` from `skuza-oss/vodka-runtimes`.

**What it does.** Frame Warp is a row of the Files tab:

- **Find on this PC** looks in every place above, in the other layers' folders, and in NVIDIA's
  download folder, and lists what it found with "✓ the signed 310.7 build" or "another version".
  **Use** points this layer at it (no copy needed: the layer is told where it is).
- **Import a file…** takes an `nvngx_latewarp.dll` you have and copies it into the folder the row
  names.
- **Get…** runs a new `scripts\Get-FrameWarp.cmd` (same checks as the other scripts: hash and
  NVIDIA signature, never overwrites).
- Under the row: "Turn it on per profile: Settings → Frame Warp" (the settings key, when the
  layer's settings list has it), and a link to the tuning variables in Options found in this layer.

**Why.** Frame Warp is just one more runtime file, so it belongs in the same table; finding it on
the PC first avoids a download when another layer already has it.

### 3.7 Portable copy (feature 7)

Tools → **Make a portable copy…** opens a short wizard:

1. **Where to:** a folder (empty, or new).
2. **What to take:** ticked layers (each with its size); for each, its translated shaders and
   pipeline lists ("small, works on any PC"), or its whole cache ("large; compiled pipelines only
   help on a PC with the same graphics card and driver"); the pipeline library; profiles and
   ReShade profiles. **Players and their saves** are off by default, with a note.
3. **Copy**, with a progress bar and the size left.

The result is a folder with `vice-deck.exe`, `portable.flag`, `config.json` (paths written relative
to the folder: `.\layers\<name>\…`, `.\caches\<name>\…`), the layers, caches and library. On the
other PC it starts with everything set up except the game folder, which it asks for. The game
itself is never copied.

**Why.** A wizard because it's a rare job with a few real choices, and the defaults (no saves, only
what transfers) are what someone moving to a second PC wants.

### 3.8 Settings for every layer (feature 8)

Options & paths → **For every layer**: a list of `NAME=value` lines, each with an on/off tick, such
as `LARP_OWNED=1` or `LARP_RT=HARDWARE`. They are plain lines: no presets, no labels (Zac's rule:
no defaults for entitlement keys). Under the list: "Passed to every layer. A layer's own lines and
launch options win over these. On a layer with another prefix (Darner, mandy) a `LARP_` name is
passed with that layer's prefix (`DARNER_RT`)."

On each layer's Launch options tab, **From every layer** lists the same lines with a tick per line,
"Pass to this layer", on by default, so one layer can opt out.

Order at Play: every-layer lines, then the layer's own extra lines, then launch options (layer,
profile, player). The later one wins.

**Why.** "For every layer" is a launcher-wide choice, so it sits with the launcher's options; the
opt-out is a layer's choice, so it sits on the layer's page.

### 3.9 The layer's other ini files (feature 9)

**Research.** Layers write more than settings.ini into their data folder: larp-more-better writes
`7952987A\menu_style.ini`, and others may follow. (larp-more-better also reads an `env.ini` in its
install folder, whose values win over the environment: Vice Deck warns about that on the Launch
options tab, since it can silently undo a launch option.)

**What it does.** After the layer's own data folder is made (3.1) and after each preload, Vice Deck
lists the ini files in it (except `settings.ini` and `bindings.ini`). The Settings files tab shows
each one with its keys and the layer's own values, and a field per key for **this layer's value**.
Settings profiles get the same section, **Other settings files**, for **the profile's value**.

At Play and Preload, for each file that has a value set: the player's copy (or the layer's own one
when the player has none yet) gets those keys changed and nothing else, profile over layer. A file
with no values set is left alone, so the layer keeps managing it. Keys changed in the game are not
offered back (only settings.ini's are, as today).

**Why.** It follows how settings.ini already works (layer, then profile), so there's nothing new
to learn, and leaving untouched files to the layer avoids fighting a layer that keeps its own
state there (menu_style.ini stores values to restore later).

### 3.10 The pipeline library (feature 10)

**Research.** A larp-family cache keeps the pipelines the game has asked for in
`<cache>\pipelines\`: `drawn-pipelines.txt`, `quad-pipelines.txt`, `dispatched-compute.txt` (lists
of pipeline keys, a line each), and `created-pipelines.bin` / `created-shaders.bin` (the
descriptions). They don't depend on the layer version: Zac's own `seed-and-preload.cmd` copied
them from v0.7.3's cache into v0.8.0's (`seeded-from.txt`) so v0.8.0's warm-up was complete. The
compiled pipelines (`blobs\`) and translations are version and driver specific and are not part of
this.

**What it does.**

- After every Play and Preload on a layer whose cache has these lists, they are added to Vice
  Deck's **pipeline library** (`pipeline-library\`): the key lists as a union (every pipeline any
  layer ever saw), and the description files from whichever cache has the most. Each source is
  noted (layer, version, time, counts).
- A layer's **Preload & pipelines** tab says: "This layer knows 6,130 pipelines. The library knows
  6,410. **Copy in** (the next Preload builds all of them)". Copy in adds the missing keys to the
  layer's lists (nothing is removed), copies the description files when the layer's are smaller
  (the old ones go to `_to_delete`), and writes `seeded-from.txt` as Zac's script did.
- After a layer is added, the dialog that shows its files also offers **Start with the pipelines
  your other layers found**.
- Tools → **Pipeline library** shows what it holds and its sources.

Only kinds marked `pipelineLibrary` in `layer_kinds.json` take part (VODKA, larp, larp-more-better,
MiniXS); Darner and mandy keep their own formats and are left alone.

**Why.** Collecting is automatic, so the library is always full without anyone thinking about it;
copying in is one button at the two moments it matters (a new layer, or a layer that seems to
stutter).

### 3.11 Preload choices (feature 11)

The Preload button becomes **Preload ▾**. The main part runs the layer's chosen preload; the ▾
opens a list for that layer, each with one sentence:

| Layer | Choices |
| --- | --- |
| VODKA | **Full setup** (recommended for a new layer: translate shaders, Balanced, then warm every known pipeline; hours), **Warm pipelines** (the game opens, builds the pipelines it knows and closes), **Prepare shaders: Full / Balanced / Fast** |
| larp, MiniXS, larp-more-better | **Preload** (the layer's own preload, exits by itself) |
| Darner | **Preload the pipelines runs used** (`--used`, the default once a run has played), **Preload every pipeline** (`--all`) |
| mandy | **First start** (required once) |

The list comes from `layer_kinds.json` (`preloadModes`), so a new layer version with new modes
needs only a data change. The chosen one is remembered per layer (Preload & pipelines tab), and the
button's tooltip names it. When the layer has no settings list yet, step 3.1 runs first,
automatically. Tools keeps its buttons for every mode, for those who use it.

**Why.** The button people already press does the right thing for the layer they're on, and the
other choices are one click away instead of on another screen.

---

## 4. What changes in the data

| File | Change |
| --- | --- |
| `config.json` → each layer | `dataDir`, `fileDirs` (runtime → folder), `fileCopy` (runtime → folder beside the exe), `args`, `gameArgs`, `preloadMode`, `iniValues` (file → key → value), `globalOff` (every-layer names this layer doesn't take), `ownLog` |
| `config.json` | `globalEnv` (`[{ line, on }]`) |
| `profiles\<id>.json` | `iniValues` |
| `layers\<id>\data\` | new: the layer's own data folder |
| `pipeline-library\` | new: the library and `sources.json` |
| `schemas\options-<sha>.json` | new: what 3.2 found in an exe |
| `players\<id>\logs\run-<time>.perf.json` | new: a session's frame reports |
| `layer_kinds.json` v7 | `preloadModes`, `preload.variants`, `pipelineLibrary`, `framewarp` var |
| `release-scripts\runtimes.json` | a FrameWarp component; `Get-FrameWarp.cmd` |

Old files read as before; every new field is optional. The old `dlssPath`, `streamlineDir`,
`sdlPath`, `dlss5Dir` stay and are what the Files tab shows for those rows.

## 5. Rules kept

- All text on screen is in `locales/en.json`; on screen a layer is a **Layer**, a settings set a
  **Profile**.
- Nothing is deleted: replaced files, old settings lists and old caches go to `_to_delete`.
- Nothing goes online: downloads stay in the scripts.
- Launch options stay launch variables; nothing is hard-coded for entitlement keys.
- No saves are written while a layer runs; the layer's own data folder never holds saves.

## 6. Not in this build

- Charts of a single session against another (the Sessions list compares numbers only).
- Offering back changes made in the game to the other ini files.
- Writing files in a layer's install folder (such as larp-more-better's `env.ini`): only a warning.
