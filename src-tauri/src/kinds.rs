//! What differs between larp, VODKA and forks, as data. The files are read in `layertypes.rs`.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Preload {
    /// `watch-log`: run normally and stop after `doneLine` + `settleSeconds`.
    /// `env-exit`: set `env`; the layer exits by itself after `doneLine`.
    pub mode: String,
    /// The completion line: one text or several (VODKA reworded it in v0.7.0); the first log
    /// line holding any of them, after ANSI codes are taken out, is the end.
    #[serde(deserialize_with = "one_or_many")]
    pub done_line: Vec<String>,
    /// The same as regular expressions; either kind matching counts.
    #[serde(deserialize_with = "one_or_many")]
    pub done_regex: Vec<String>,
    pub settle_seconds: u64,
    pub env: BTreeMap<String, String>,
    /// `command`: run these arguments instead of `play` (`{gameExe}` etc. filled in); the layer
    /// exits by itself when the preparation is done (Darner's `preload`, mandy's `first-start`).
    pub args: Vec<String>,
    /// Named variants of the preload: arguments added to its command (Darner's `--all`), used as
    /// the tool `preload:<name>`.
    pub variants: BTreeMap<String, Vec<String>>,
    /// The first version that has it ("" = every one).
    pub since: String,
    /// A file in the cache folder it can't do without.
    pub needs: String,
    /// The tool to use instead when the file or the version isn't there (`preload`).
    pub otherwise: String,
    /// Only for a layer whose `--help` lists this command: some builds of a type have no
    /// preparation of their own.
    pub needs_command: String,
}

/// One choice of the Preload button: steps run one after the other (`translate:balanced`,
/// `preload`, `preload:all`...).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PreloadMode {
    pub id: String,
    pub label: String,
    pub about: String,
    pub steps: Vec<String>,
    /// What the button does when the layer has no choice of its own.
    pub recommended: bool,
}

/// A string or a list of strings (`doneLine` was one string in older files).
fn one_or_many<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        One(String),
        Many(Vec<String>),
        Nothing(()),
    }
    Ok(match OneOrMany::deserialize(d)? {
        OneOrMany::One(s) if s.is_empty() => vec![],
        OneOrMany::One(s) => vec![s],
        OneOrMany::Many(v) => v.into_iter().filter(|s| !s.is_empty()).collect(),
        OneOrMany::Nothing(_) => vec![],
    })
}

impl Preload {
    /// The completion line(s) this log line holds (substring, case-sensitive, or a regex).
    pub fn is_done(&self, clean: &str, regexes: &[regex::Regex]) -> bool {
        self.done_line.iter().any(|d| clean.contains(d.as_str()))
            || regexes.iter().any(|r| r.is_match(clean))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProgressRule {
    pub pattern: String,
    pub fields: Vec<String>,
    /// What it counts: `shaders`, `files` (of shaders) or, left out, pipelines.
    pub unit: String,
}

/// One choice of a launch option: what it sets. `value` "" never appears (that is "default").
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OptionChoice {
    pub value: String,
    pub label: String,
    /// Environment value; None with an `env` option removes the variable.
    pub env: Option<String>,
    /// Arguments the game gets after `--`.
    pub game_args: Vec<String>,
    /// More variables this choice sets, passed as they are (PlayStation input sets two).
    pub envs: BTreeMap<String, String>,
    /// Variables it sets only where nothing else does: no other option, and no line of the
    /// layer's or of every layer's.
    pub env_defaults: BTreeMap<String, String>,
}

/// A value of one's own for a launch option, beside its choices (a limit in µs, a list).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CustomValue {
    /// `int` (whole number from `min` to `max`) or `text`.
    pub kind: String,
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub unit: String,
}

/// A named launch option (resolution, DLSS preset...): set per install and per player, empty
/// meaning "the default" (the layer's for an install, the install's for a player).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LaunchOption {
    pub key: String,
    pub label: String,
    pub about: String,
    pub env: Option<String>,
    pub choices: Vec<OptionChoice>,
    /// A value of one's own is allowed (passed as the option's `env` value).
    pub custom: Option<CustomValue>,
    /// The variable is part of the layer's warm-manifest identity: changing it makes the next
    /// start rebuild that manifest.
    pub identity: bool,
    /// The shader translator reads it: changing it re-translates the shaders it touches.
    pub retranslates: bool,
    /// The choice the layer goes by when nothing is set, shown as that.
    pub default: String,
    /// The first layer version that reads it (`0.8.0`); older layers get it greyed and unset.
    pub since: String,
    /// Where it is listed: "" (the main list), `advanced` or `shaderFixes` (folded shut).
    pub group: String,
    /// Where the value goes: `env` ("" too), `arg` (`flag` and the value, for the layer),
    /// `gameArg` (for the game), `startRow` (`key=value` in the start-rows variable) or
    /// `append` (added to the comma list in `env`).
    pub to: String,
    pub flag: String,
    /// Other options this one needs, or doesn't go with, as `key` or `key=value`: shown as a
    /// warning, never a reason to leave a value out.
    pub needs: Vec<String>,
    pub conflicts: Vec<String>,
    /// Changing it makes a finished preparation out of date.
    pub reprepare: bool,
}

/// A console profile beside Series S / X (PS5 Pro): a console plus settings and variables.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ConsoleProfile {
    pub id: String,
    pub label: String,
    /// The first layer version that has it.
    pub since: String,
    /// What `--console` gets (`series-x`).
    pub console: String,
    /// settings.ini values it brings (above the settings profile, below the player's own).
    pub settings: BTreeMap<String, String>,
    /// Added on an NVIDIA card only.
    pub settings_nvidia: BTreeMap<String, String>,
    /// Variables passed at Play (`{monitorResolution}` = the main monitor's size).
    pub env: BTreeMap<String, String>,
    /// Launch options it sets as well, by `key`; only for layers of its own type.
    pub options: BTreeMap<String, String>,
    /// Below this much video memory the choice is shown with a warning.
    #[serde(rename = "minVramGiB")]
    pub min_vram_gib: f64,
    pub about: String,
    /// A file in the layer's folder (or a folder above it) whose `key = value` lines replace
    /// `settings` when it exists, so a newer release of the layer brings its own list.
    pub settings_file: String,
}

/// What a layer's `translate` command takes, checked by running its `--help` once per exe.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TranslateCapabilities {
    /// The flag that names the console (`--console`); passed only when the help lists it.
    pub console_flag: String,
    /// The layer version that brought the flag: a layer whose version can't be read counts
    /// as at least this one when its help lists the flag.
    pub console_flag_since: String,
}

/// Settings a quality preset writes (VODKA's launcher presets).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QualityPreset {
    pub id: String,
    pub label: String,
    pub about: String,
    pub settings: BTreeMap<String, String>,
    pub settings_nvidia: BTreeMap<String, String>,
    pub settings_other: BTreeMap<String, String>,
    /// Launch options it sets as well, and the console: a picture the layer's own launcher makes
    /// from a console, an output size and settings together.
    pub options: BTreeMap<String, String>,
    pub console: String,
}

/// How to ask a layer whether NVIDIA's profile is set, without setting it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NvProfileCheck {
    pub args: Vec<String>,
    /// The exit code that means it isn't set yet (0: it is).
    pub not_set: i32,
}

/// How a kind's native mods are switched: a folder variable and an "off" variable.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ModsSupport {
    pub dir_env: Option<String>,
    pub off_env: Option<String>,
    /// The folder is passed on every start, not only when a player has a mods folder of their own.
    pub always: bool,
}

/// What tells this type's exe from another's.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Detect {
    /// One of these has to match (letter case aside).
    pub exe_names: Vec<String>,
    /// The prefix most of the variable names inside the exe have.
    pub prefix_in_exe: String,
    /// Starts of the names of folders it is found in.
    pub folder_names: Vec<String>,
    /// How its SOURCE-COMMIT.txt starts.
    pub source_commit: String,
    /// Files beside it that no other type has.
    pub markers: Vec<String>,
    /// Where the exe is inside the layer's own folder (`bin`, `target/*`), so the folder above is
    /// the layer. `*` is any one name.
    pub exe_folders: Vec<String>,
    /// Scripts of the layer's that hold its settings, besides `<type>-env.cmd`.
    pub settings_scripts: Vec<String>,
}

/// A folder or file a layer is told about by a variable: `"NAME"`, or an object.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", from = "PathVarText")]
pub struct PathVar {
    pub env: String,
    /// The file inside the folder that the variable names, for a role that is a file.
    pub file: Option<String>,
    pub always: bool,
    /// Where it is when a layer is added, best first (`{layerDir}/cache`). A `.txt` is a file that
    /// holds the folder's path.
    pub look: Vec<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum PathVarText {
    Name(String),
    #[serde(rename_all = "camelCase")]
    Full {
        env: String,
        #[serde(default)]
        file: Option<String>,
        #[serde(default)]
        always: bool,
        #[serde(default)]
        look: Vec<String>,
    },
}

impl From<PathVarText> for PathVar {
    fn from(t: PathVarText) -> PathVar {
        match t {
            PathVarText::Name(env) => PathVar { env, ..Default::default() },
            PathVarText::Full { env, file, always, look } => PathVar { env, file, always, look },
        }
    }
}

/// One library a layer uses. `env`: told by a variable; `place`: the files have to be there.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Library {
    pub version: String,
    pub env: Option<String>,
    /// Names other versions of the layer have for the same folder: sent as well.
    pub also_env: Vec<String>,
    pub place: Option<String>,
    /// What the variable holds: `folder` (the default) or `file`.
    pub value: String,
    pub required: bool,
    /// Only while this launch option is on: `key=value`.
    pub when: String,
    /// Other libraries whose files the layer looks for in the same folder.
    pub with: Vec<String>,
    /// The layer writes in the folder, so each one gets a folder of its own.
    pub per_layer: bool,
    /// The library whose folder this one's files have to be in too: the layer is told where they
    /// are, but NVIDIA's code only looks in that other folder.
    pub beside: String,
    /// Folders it is in when a layer is added, best first, and the file that has to be there.
    pub look: Vec<String>,
    pub look_for: String,
}

/// Values that go together in one variable, `key=value` each (Suspect's F10 start rows).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StartRows {
    pub env: String,
    pub join: String,
    /// Put before a row to hold it for the whole run.
    pub force: String,
}

/// Where the layer's list of settings comes from.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SettingsList {
    /// `short-start` (the layer writes its settings.ini on a first start), `file` or `command`.
    pub how: String,
    pub path: String,
    pub args: Vec<String>,
}

/// What may stand in a layer type's arguments and option values.
pub const PLACEHOLDERS: [&str; 10] = [
    "{gameExe}", "{gameDir}", "{cacheDir}", "{dataDir}", "{exeDir}", "{consoleArgs}",
    "{prepareArgs}", "{prepareConsoleArgs}", "{heapMb}", "{otherExes}",
];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Kind {
    pub label: String,
    /// How a layer of this type is recognised.
    pub detect: Detect,
    /// Names of its processes, for "already running".
    pub process_names: Vec<String>,
    /// The starts of its variables, without the `_`: `LARP`, `DARNER`... The first is the main
    /// one; names with any of them are cleared before a start.
    pub prefixes: Vec<String>,
    /// Role (`game`, `cache`, `data`, `bindings`, `shaderReplace`, `mods`) → its variable.
    pub paths: BTreeMap<String, PathVar>,
    /// Library (`dlss`, `streamline`, `fsr`...) → how the layer is told where it is.
    pub libraries: BTreeMap<String, Library>,
    /// Variables sent on every start.
    pub fixed: BTreeMap<String, String>,
    pub start_rows: Option<StartRows>,
    pub prepare: Option<crate::prepare::PrepareInfo>,
    /// More commands of the layer's own that prepare something, used as the tool `run:<name>`.
    pub prepare_commands: BTreeMap<String, Preload>,
    pub settings_list: Option<SettingsList>,
    pub play: Vec<String>,
    pub preload: Option<Preload>,
    pub translate: Option<Vec<String>>,
    pub nv_profile: Option<Vec<String>>,
    pub nv_profile_check: Option<NvProfileCheck>,
    pub progress: Vec<ProgressRule>,
    /// Arguments for `{prepareArgs}` in `translate`, by mode (full, balanced, fast).
    pub prepare_modes: BTreeMap<String, Vec<String>>,
    pub launch_options: Vec<LaunchOption>,
    pub mods: Option<ModsSupport>,
    /// Where the layer keeps its data when started on its own, under `%LOCALAPPDATA%`
    /// (`larp\data` when empty).
    pub default_data: String,
    pub translate_capabilities: Option<TranslateCapabilities>,
    pub console_profiles: Vec<ConsoleProfile>,
    pub quality_presets: Vec<QualityPreset>,
    /// The Preload button's choices for this kind (empty: the plain preload).
    pub preload_modes: Vec<PreloadMode>,
    /// The cache keeps the title's pipeline lists in `pipelines\` (larp family): they go into
    /// the pipeline library and can be copied into another layer's cache.
    pub pipeline_library: bool,
    /// `source-build`: a build from source has to be told where its replacement shaders are
    /// (a release brings them beside its exe). Empty: it needs none, or finds them itself.
    pub shader_replace: String,
}

/// A layer version, `0.8.0` → (0, 8, 0).
pub type Ver = (u32, u32, u32);

pub fn parse_ver(s: &str) -> Option<Ver> {
    static RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(\d+)\.(\d+)\.(\d+)").unwrap());
    let c = RE.captures(s)?;
    Some((c[1].parse().ok()?, c[2].parse().ok()?, c[3].parse().ok()?))
}

/// Whether a layer of version `have` has something that came in `since` ("" = always).
/// An unknown version counts as having it.
pub fn has_since(since: &str, have: Option<Ver>) -> bool {
    match (parse_ver(since), have) {
        (Some(s), Some(h)) => h >= s,
        _ => true,
    }
}

/// What the launch options of a start come to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resolved {
    /// Variables to set, or to take away (None).
    pub env: Vec<(String, Option<String>)>,
    /// Variables to set where nothing else has.
    pub env_defaults: Vec<(String, String)>,
    /// Entries added to a comma list, after what the variable holds already.
    pub append: Vec<(String, String)>,
    /// `key=value` entries for the start-rows variable.
    pub rows: Vec<String>,
    /// Arguments for the layer, and for the game.
    pub args: Vec<String>,
    pub game_args: Vec<String>,
}

impl Kind {
    /// The main prefix of the layer's variables.
    pub fn prefix(&self) -> &str {
        self.prefixes.first().map_or("LARP", |p| p.as_str())
    }

    /// Whether a layer of this type can't do without a shader-replace folder.
    pub fn needs_shader_replace(&self, source_build: bool) -> bool {
        source_build && self.shader_replace == "source-build"
    }

    /// The variable for one of Vice Deck's own folders, when the layer has one.
    pub fn path_env(&self, role: &str) -> Option<&str> {
        self.paths.get(role).map(|p| p.env.as_str())
    }

    /// The variable that names a library's folder or file, when the layer has one.
    pub fn library_env(&self, id: &str) -> Option<&str> {
        self.libraries.get(id)?.env.as_deref()
    }

    /// Every variable name the type itself sets.
    pub fn variables(&self) -> Vec<&str> {
        let mut v: Vec<&str> = vec![];
        v.extend(self.paths.values().map(|p| p.env.as_str()));
        v.extend(self.libraries.values().filter_map(|l| l.env.as_deref()));
        v.extend(self.libraries.values().flat_map(|l| &l.also_env).map(String::as_str));
        v.extend(self.fixed.keys().map(String::as_str));
        v.extend(self.start_rows.iter().map(|r| r.env.as_str()));
        v.extend(self.mods.iter().flat_map(|m| [&m.dir_env, &m.off_env]).flatten().map(String::as_str));
        v.extend(self.preload.iter().chain(self.prepare_commands.values()).flat_map(|p| p.env.keys()).map(String::as_str));
        for o in &self.launch_options {
            v.extend(o.env.as_deref());
            v.extend(o.choices.iter().flat_map(|c| c.envs.keys().chain(c.env_defaults.keys())).map(String::as_str));
        }
        v
    }

    /// The type as the tool `run:<name>` sees it: that command in place of the usual preload, so
    /// its arguments, variables and finish line are the ones that count. Unchanged for any other.
    pub fn for_tool(&self, tool: &str) -> Kind {
        let mut k = self.clone();
        if let Some(c) = tool.strip_prefix("run:").and_then(|id| self.prepare_commands.get(id)) {
            k.preload = Some(Preload { mode: "command".into(), ..c.clone() });
        }
        k
    }

    /// The tool to start for `tool`: the command's own `otherwise` when this layer is too old for
    /// it, or the file it needs isn't in the cache folder.
    pub fn tool_for(&self, tool: &str, version: Option<Ver>, cache: Option<&std::path::Path>) -> String {
        let Some(c) = tool.strip_prefix("run:").and_then(|id| self.prepare_commands.get(id)) else {
            return tool.into();
        };
        let named = c.args.iter().any(|a| a.contains("{cacheDir}")) || !c.needs.is_empty();
        let there = cache.is_some_and(|d| c.needs.is_empty() || d.join(&c.needs).is_file());
        if c.otherwise.is_empty() || (has_since(&c.since, version) && (!named || there)) { tool.into() } else { c.otherwise.clone() }
    }

    /// Every argument and option value, where placeholders can stand.
    pub fn commands(&self) -> Vec<&String> {
        let mut v: Vec<&String> = self.play.iter().collect();
        v.extend(self.translate.iter().flatten());
        v.extend(self.nv_profile.iter().flatten());
        v.extend(self.nv_profile_check.iter().flat_map(|c| &c.args));
        v.extend(self.prepare_modes.values().flatten());
        v.extend(self.preload.iter().chain(self.prepare_commands.values()).flat_map(|p| p.args.iter().chain(p.variants.values().flatten())));
        v.extend(self.fixed.values());
        v.extend(self.settings_list.iter().flat_map(|s| s.args.iter().chain([&s.path])));
        v.extend(self.libraries.values().filter_map(|l| l.place.as_ref()));
        for c in self.launch_options.iter().flat_map(|o| &o.choices) {
            v.extend(c.env.iter().chain(&c.game_args).chain(c.envs.values()).chain(c.env_defaults.values()));
        }
        v
    }

    /// `%LOCALAPPDATA%\<default_data>`, the folder the layer uses on its own.
    pub fn default_data_parts(&self) -> Vec<String> {
        let d = self.default_data.trim();
        let d = if d.is_empty() { r"larp\data" } else { d };
        d.split(['\\', '/'])
            .filter(|p| !p.is_empty())
            .map(String::from)
            .collect()
    }

    /// The environment changes and game arguments of the chosen options. `install` and `player`
    /// map option keys to choice values; the player's wins, empty means not chosen.
    /// The choice in effect for one launch option: the player's, else the install's.
    pub fn choice(
        &self,
        install: &BTreeMap<String, String>,
        player: &BTreeMap<String, String>,
        key: &str,
    ) -> Option<String> {
        let o = self.launch_options.iter().find(|o| o.key == key)?;
        let v = player
            .get(key)
            .filter(|v| !v.is_empty())
            .or_else(|| install.get(key).filter(|v| !v.is_empty()))?;
        o.choices
            .iter()
            .find(|c| &c.value == v)
            .map(|c| c.value.clone())
    }

    /// The launch options in effect, each put where its layer takes it. The player's choice wins
    /// over the install's; options a layer of `version` doesn't read yet are left out.
    pub fn resolve_options_for(
        &self,
        install: &BTreeMap<String, String>,
        player: &BTreeMap<String, String>,
        version: Option<Ver>,
    ) -> Resolved {
        let mut out = Resolved::default();
        for o in &self.launch_options {
            if !has_since(&o.since, version) {
                continue;
            }
            let pick = player
                .get(&o.key)
                .filter(|v| !v.is_empty())
                .or_else(|| install.get(&o.key).filter(|v| !v.is_empty()));
            let Some(v) = pick else { continue };
            let value = match o.choices.iter().find(|c| &c.value == v) {
                Some(c) => {
                    for (k, v) in &c.envs {
                        out.env.push((k.clone(), Some(v.clone())));
                    }
                    out.env_defaults.extend(c.env_defaults.clone());
                    out.game_args.extend(c.game_args.iter().cloned());
                    c.env.clone()
                }
                // A value the kind doesn't list is passed as it is: the layer decides.
                None if v != "default" => Some(v.clone()),
                None => continue,
            };
            let as_args = |value: Option<String>| {
                let flag = Some(o.flag.clone()).filter(|f| !f.is_empty());
                // A flag goes with its value, or not at all.
                value.into_iter().flat_map(move |v| flag.clone().into_iter().chain([v]))
            };
            match o.to.as_str() {
                "arg" => out.args.extend(as_args(value)),
                "gameArg" => out.game_args.extend(as_args(value)),
                "startRow" => out.rows.extend(value.map(|v| format!("{}={v}", o.key))),
                "append" => {
                    if let (Some(var), Some(v)) = (&o.env, value) {
                        out.append.push((var.clone(), v));
                    }
                }
                _ => {
                    if let Some(var) = &o.env {
                        out.env.push((var.clone(), value));
                    }
                }
            }
        }
        out
    }
}

impl Kind {
    /// Launch options this kind doesn't list but another does (a profile's Resolution or RT on
    /// any layer): passed anyway, the other kind's variable under this kind's prefix
    /// (`LARP_RT` → `DARNER_RT`), with the other kind's value for that choice, else the value.
    pub fn foreign_options(
        &self,
        all: &Kinds,
        install: &BTreeMap<String, String>,
        player: &BTreeMap<String, String>,
    ) -> Vec<(String, Option<String>)> {
        let mut keys: Vec<&String> = player.keys().chain(install.keys()).collect();
        keys.sort();
        keys.dedup();
        let mut env = vec![];
        for key in keys {
            if self.launch_options.iter().any(|o| &o.key == key) {
                continue;
            }
            let Some(v) = player
                .get(key)
                .filter(|v| !v.is_empty())
                .or_else(|| install.get(key).filter(|v| !v.is_empty()))
            else {
                continue;
            };
            if v == "default" {
                continue;
            }
            let found = all.kinds.values().find_map(|k| {
                let o = k.launch_options.iter().find(|o| &o.key == key)?;
                let var = o.env.as_ref().filter(|_| matches!(o.to.as_str(), "" | "env"))?;
                let suffix = var.strip_prefix(&format!("{}_", k.prefix()))?.to_string();
                let value = match o.choices.iter().find(|c| &c.value == v) {
                    Some(c) => c.env.clone(),
                    None => Some(v.clone()),
                };
                Some((suffix, value))
            });
            if let Some((suffix, value)) = found {
                env.push((format!("{}_{suffix}", self.prefix()), value));
            }
        }
        env
    }
}

#[derive(Clone, Debug, Default)]
pub struct Kinds {
    pub kinds: BTreeMap<String, Kind>,
    /// Each type's joined description, for the changes older versions need.
    pub joined: BTreeMap<String, serde_json::Value>,
    /// Types that come from an added file, or are changed by one → the file.
    pub added: BTreeMap<String, String>,
    /// The added files that are used, with the type each one is about.
    pub files: Vec<crate::layertypes::UsedFile>,
    pub problems: Vec<crate::layertypes::Problem>,
}

impl Kind {
    /// The console profile with this id, if the kind has one.
    pub fn console_profile(&self, id: &str) -> Option<&ConsoleProfile> {
        self.console_profiles.iter().find(|p| p.id == id)
    }
}

impl Kinds {
    pub fn process_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .kinds
            .values()
            .flat_map(|k| k.process_names.clone())
            .filter(|n| !n.is_empty())
            .collect();
        v.sort();
        v.dedup();
        v
    }
}
