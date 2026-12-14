//! layer_kinds.json (spec 7.4): what differs between larp, VODKA and forks, as data.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Preload {
    /// `watch-log`: run normally and stop after `doneLine` + `settleSeconds`.
    /// `env-exit`: set `env`; the layer exits by itself after `doneLine`.
    pub mode: String,
    pub done_line: String,
    pub settle_seconds: u64,
    pub env: BTreeMap<String, String>,
    /// `command`: run these arguments instead of `play` (`{gameExe}` etc. filled in); the layer
    /// exits by itself when the preparation is done (Darner's `preload`, mandy's `first-start`).
    pub args: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProgressRule {
    pub pattern: String,
    pub fields: Vec<String>,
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
}

/// How a kind's native mods are switched: a folder variable and an "off" variable.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ModsSupport {
    pub dir_env: Option<String>,
    pub off_env: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Kind {
    pub label: String,
    pub process_name: String,
    pub play: Vec<String>,
    pub preload: Option<Preload>,
    pub translate: Option<Vec<String>>,
    pub nv_profile: Option<Vec<String>>,
    pub bindings_env: Option<String>,
    pub bindings_file: Option<String>,
    pub progress: Vec<ProgressRule>,
    /// Arguments for `{prepareArgs}` in `translate`, by mode (full, balanced, fast).
    pub prepare_modes: BTreeMap<String, Vec<String>>,
    pub launch_options: Vec<LaunchOption>,
    pub mods: Option<ModsSupport>,
    /// The start of the layer's environment variables, without the `_`: `LARP` (the default),
    /// `DARNER`, `LEONIDA`... Vice Deck's own variables (game, cache and data folders, DLSS...)
    /// are this prefix plus the shared name, e.g. `DARNER_DATA_DIR`.
    pub env_prefix: Option<String>,
    /// Folders the layer has no variable for (`XESS_PATH`...): Vice Deck doesn't set them.
    pub no_env: Vec<String>,
    /// Where the layer keeps its data when started on its own, under `%LOCALAPPDATA%`
    /// (`larp\data` when empty).
    pub default_data: String,
}

impl Kind {
    /// `LARP`, or the kind's own prefix.
    pub fn prefix(&self) -> &str {
        self.env_prefix
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .unwrap_or("LARP")
    }

    /// The kind's name for one of Vice Deck's own variables (`DATA_DIR` -> `DARNER_DATA_DIR`);
    /// None when the layer has no such variable.
    pub fn var(&self, name: &str) -> Option<String> {
        if self.no_env.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            return None;
        }
        Some(format!("{}_{name}", self.prefix()))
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

    pub fn resolve_options(
        &self,
        install: &BTreeMap<String, String>,
        player: &BTreeMap<String, String>,
    ) -> (Vec<(String, Option<String>)>, Vec<String>) {
        let mut env = vec![];
        let mut args = vec![];
        for o in &self.launch_options {
            let pick = player
                .get(&o.key)
                .filter(|v| !v.is_empty())
                .or_else(|| install.get(&o.key).filter(|v| !v.is_empty()));
            let Some(v) = pick else { continue };
            match o.choices.iter().find(|c| &c.value == v) {
                Some(c) => {
                    if let Some(var) = &o.env {
                        env.push((var.clone(), c.env.clone()));
                    }
                    args.extend(c.game_args.iter().cloned());
                }
                // A value the kind doesn't list is passed as it is: the layer decides.
                None if v != "default" => {
                    if let Some(var) = &o.env {
                        env.push((var.clone(), Some(v.clone())));
                    }
                }
                None => {}
            }
        }
        (env, args)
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
                let var = o.env.as_ref()?;
                let suffix = var.strip_prefix(&format!("{}_", k.prefix()))?.to_string();
                let value = match o.choices.iter().find(|c| &c.value == v) {
                    Some(c) => c.env.clone(),
                    None => Some(v.clone()),
                };
                Some((suffix, value))
            });
            if let Some((suffix, value)) = found {
                if let Some(var) = self.var(&suffix) {
                    env.push((var, value));
                }
            }
        }
        env
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Kinds {
    pub version: u32,
    pub kinds: BTreeMap<String, Kind>,
}

impl Kinds {
    pub fn process_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .kinds
            .values()
            .map(|k| k.process_name.clone())
            .filter(|n| !n.is_empty())
            .collect();
        v.sort();
        v.dedup();
        v
    }
}
