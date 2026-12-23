# Layer types

A layer type is one `.json` file that tells Vice Deck how to recognise, start and prepare one kind
of layer. A new layer, or a layer whose folders or variables changed, needs a new file and not a
new Vice Deck.

## Adding or changing one

1. Put the file in the `layer-types` folder in Vice Deck's data folder (**Open folder**
   under the table on the Layers page). Any name ending in `.json` works.
2. Press **Reload** on the Layers page. Nothing may be running.
3. The page lists the file as new, with every command it can start. Read those, then press **OK, I've seen these**.

- A new `id` adds a type. The `id` of a built-in type (`darner`, `larp`, `larp-more-better`,
  `mandy`, `minixs`, `tequila`, `victory`, `victory-suspect`, `vodka`) changes only what the file lists.
- A file with a mistake is left out, and the page says what is wrong. A field nothing reads (a
  misspelled one) is a warning; the rest of the file is used.
- To undo a file, move it out of the folder and press Reload.
- **A file decides which programs run and with what.** Only add files from people you trust.

## The smallest file

For a layer that works like larp, with variables of its own:

```json
{
  "format": 1,
  "id": "my-layer",
  "label": "My layer",
  "extends": "larp-family",
  "detect": {
    "exeNames": ["mylayer.exe"],
    "prefixInExe": "MYLAYER",
    "folderNames": ["mylayer"]
  },
  "prefixes": ["MYLAYER"],
  "processNames": ["mylayer"]
}
```

## How files are joined

`extends` names what the file builds on: `larp-family`, or any type's `id`. The file is laid on it:

- fields replace fields, one by one, inside blocks too;
- lists of things with a `key`, `use`, `id` or `value` are joined by that name, and
  `"remove": true` drops one;
- any other list replaces the whole list;
- `null` takes a field away.

`{prefix}` anywhere becomes the first of `prefixes`: `"{prefix}_GAME_DIR"` is `MYLAYER_GAME_DIR`.

These words are filled in at a start, in arguments and values: `{gameExe}`, `{gameDir}`,
`{cacheDir}`, `{dataDir}`, `{exeDir}`, `{consoleArgs}`, `{prepareArgs}`, `{prepareConsoleArgs}`,
`{heapMb}`, `{otherExes}`.

## Every field

### The type

| Field | What it is |
| --- | --- |
| `format` | Always `1`. |
| `id` | Small letters, digits and `-`. |
| `label` | The name shown. |
| `extends` | What it builds on. |
| `prefixes` | How its variables start, the main one first. Former names go after it: they are cleared before a start. |
| `processNames` | Its processes without `.exe`, for "already running". |
| `versions` | What differs by version (below). |

A type can only set variables that start with one of its prefixes.

### `detect`: recognising it

| Field | What it is |
| --- | --- |
| `exeNames` | The exe's names. One has to match. If a build leaves a copy under a second name, put the real one first. |
| `prefixInExe` | The prefix most variable names inside the exe have. The strongest sign when types share an exe name. |
| `sourceCommit` | How the first line of its `SOURCE-COMMIT.txt` starts, if it has one. |
| `markers` | Files or folders only this type has, from the layer's folder or the exe's. |
| `folderNames` | Text in its folder's name. **Find layers next to the launcher** looks in folders that start with it. |
| `exeFolders` | Where the exe is inside the layer's folder. `*` is any one name. Built in: `target/*`, `target/*/*`, `bin`, `dist`. |
| `settingsScripts` | Scripts whose variables are used for a new layer without asking, besides `<type>-env.cmd`. |

Look at both a clean build from source and the unpacked release when you fill these in. When no type
fits well enough, Vice Deck leaves the type for you to choose.

### `paths`: Vice Deck's own folders

By role: `game`, `cache`, `data`, `bindings`, `shaderReplace`, `mods`. Each is a variable's name, or:

| Field | What it is |
| --- | --- |
| `env` | The variable. |
| `file` | The file in the folder that the variable names (`bindings.ini`). |
| `always` | Send it on every start. |
| `look` | Where it is when a layer is added, best first. Each starts with `{layerDir}` or `{exeDir}`. A `.txt` is a file that holds the path. |

### `libraries`: DLSS, Streamline and others

By name: `dlss`, `streamline`, `sdl3`, `fsr`, `xess`, `framewarp`. `null` says the layer doesn't
have it.

| Field | What it is |
| --- | --- |
| `env` | The variable that tells the layer where it is. |
| `alsoEnv` | Names other versions have for it: sent as well. |
| `value` | `folder` (as when left out) or `file`: what the variable holds. |
| `look`, `lookFor` | Folders it is in when a layer is added, and the file that has to be there. Used for DLSS, Streamline and SDL. |
| `place` | The folder the files have to be in, for a layer without a variable. |
| `version` | The version the layer is made for. |
| `required` | The layer doesn't start without it. |
| `when` | Only while a launch option is on: `key=value`. |
| `with` | Other libraries the layer looks for in the same folder. |
| `beside` | The library whose folder these files have to be in as well: they are linked there before each start. For Frame Warp, where the layer's Streamline makes NVIDIA's code look only in the DLSS folder. |
| `perLayer` | `true`: the layer writes in the folder, so each layer gets its own. |

### Starting

| Field | What it is |
| --- | --- |
| `play` | The arguments of a normal start. |
| `fixed` | Variables sent on every start, with their values. |
| `mods` | `dirEnv`: the mods folder's variable; `always`: send it even when a player has no folder; `offEnv`: the variable that turns mods off. |
| `startRows` | Several values in one variable: `env`, `join` (what goes between them) and `force` (put before one to hold it for the whole run). |
| `defaultData` | Where it keeps its data when started on its own, under `%LOCALAPPDATA%`. |
| `settingsList` | How Vice Deck gets the list of settings. `how`: `short-start` (the layer writes its `settings.ini` on a first start). `file` (it comes with the layer, at `path`: `{exeDir}\default-settings.ini`; when that isn't there, as `short-start`). `args` is for another way, which nothing uses yet. |
| `nvProfile` | Arguments of the command that sets up NVIDIA's profile. It runs as administrator. |
| `nvProfileCheck` | `args` that only ask whether that profile is set, and `notSet`: the exit code that says it isn't. Left out: the command above is run without administrator rights to find out. |
| `shaderReplace` | `source-build`: a build from source has to be told where its replacement shaders are. |
| `pipelineLibrary` | `true`: its cache keeps pipeline lists that can be shared. |

### `options`: launch options

A name from the shared list (`resolution`, `dlss_preset`, `mfg_unlocker`, `dlss5`, `rt`,
`perf_overlay`, `tearing`, `gpu_crash_diagnostics`), `{ "use": name, ... }` to change part of one, or
a whole one:

| Field | What it is |
| --- | --- |
| `key` | Its name in saved settings. |
| `label`, `about` | What is shown. |
| `env` | The variable. |
| `to` | Where the value goes: `env` (as when left out), `arg` (after `flag`, for the layer), `gameArg` (for the game), `startRow`, or `append` (added to the list in `env`). |
| `flag` | The argument, for `arg`. |
| `choices` | Each with `value`, `label`, and what it sets if not the value itself: `env`, `envs` (more variables), `envDefaults` (variables set only where no other option and no extra line sets them) or `gameArgs`. |
| `custom` | A value of your own: `kind` (`int` or `text`), `min`, `max`, `unit`. |
| `default` | The choice the layer goes by when nothing is set. Only shown; nothing is passed for it. |
| `since` | The first layer version that has it. |
| `group` | `advanced` or `shaderFixes`: listed folded shut. |
| `needs`, `conflicts` | Other options, as `key` or `key=value`. Only a warning. |
| `identity` | Changing it makes the next start check every pipeline again. |
| `retranslates` | Changing it translates shaders again. |
| `reprepare` | Changing it makes a finished preparation out of date. A variable always does, unless `prepare.ignoreEnv` lists it; a `startRow` only with this. |

### Preparing

| Field | What it is |
| --- | --- |
| `preload` | `mode`: `env-exit` (set `env`; it exits by itself), `watch-log` (start normally and stop after the last line) or `command` (run `args`). `doneLine` or `doneRegex`: the log line that ends it; `settleSeconds`: how long to wait after it; `variants`: more arguments by name; `needsCommand`: only for a layer whose `--help` lists this command (some builds of a type have no preparation). |
| `translate` | Arguments of the command that translates shaders. |
| `translateCapabilities` | `consoleFlag` and `consoleFlagSince`: the flag that names the console, and the version that brought it. |
| `prepareModes` | What `{prepareArgs}` becomes, by mode: `full`, `balanced`, `fast`. |
| `preloadModes` | The choices shown: `id`, `label`, `about`, `steps` (`preload`, `preload:<variant>`, `translate:<mode>`), `recommended`. |
| `prepareCommands` | More commands of the layer's own that prepare something, by name; a step uses one as `run:<name>`. Fields as in `preload` (`args`, `doneLine`...), `env` (variables only this command gets), and `since` (the first version that has it), `needs` (a file in the cache folder it can't do without) and `otherwise` (the step used when either is missing). `{cacheDir}` and `{gameDir}` can stand in `args`. |
| `prepare` | What the **Prepare** button does. `quick` and `full`: steps, as in `preloadModes`. `settings`: settings the shaders are made for, so changing one means preparing again. `ignoreEnv`: variables that change nothing in what is prepared (`NAME`, or `NAME*` for a start). `warnings`: log lines (regular expressions) that mean something was left out. `recorded`: the file in the cache folder where games write down their pipelines, for a layer that can only make those; Vice Deck then asks for preparing again after the first game. Without `prepare`, both choices do the recommended `preloadModes` entry. |
| `progress` | How to read progress from the log: `pattern` (a regular expression) and `fields`, one for each group: `done`, `total`, `left`, `listed`, `queued`, `complete`. `unit`: what it counts, `shaders` or `files` (of shaders); pipelines when left out. |

### Profiles

| Field | What it is |
| --- | --- |
| `consoleProfiles` | Choices beside Series S and X: `id`, `label`, `about`, `since`, `console` (`series-x`), `settings`, `settingsNvidia`, `options` (launch options it sets, by `key`), `env`, `minVramGiB`, `settingsFile` (a file of the layer's that replaces `settings`). |
| `qualityPresets` | Settings written together: `id`, `label`, `about`, `settings`, `settingsNvidia`, `settingsOther`; also `options` (launch options, by `key`) and `console`. |

### `versions`: what differs by version

A list. Each entry has `before` or `since` (or both) and one of:

- `set`: fields laid on the type, joined as above;
- `renamePrefix`: `{ "from": "NEW", "to": "OLD" }`, for a layer that was renamed.

```json
"versions": [{ "before": "1.1.0", "renamePrefix": { "from": "MYLAYER", "to": "OLDNAME" } }]
```
