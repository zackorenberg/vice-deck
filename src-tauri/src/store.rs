//! Where the launcher keeps its files, and `config.json`.
use crate::util::{read_json, write_json};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const TITLE_ID: &str = "7952987A";

/// The launcher's folders: `exe_dir` holds the exe; `root` holds config, profiles, players...
#[derive(Clone, Debug)]
pub struct Root {
    pub exe_dir: PathBuf,
    pub root: PathBuf,
    pub portable: bool,
}

impl Root {
    pub fn detect() -> Result<Root> {
        let exe = std::env::current_exe()?;
        let exe_dir = exe
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        // A test or development override, never set by the launcher itself.
        if let Ok(dir) = std::env::var("PLAYTHROUGH_LAUNCHER_ROOT") {
            if !dir.trim().is_empty() {
                let root = PathBuf::from(dir.trim());
                std::fs::create_dir_all(&root)?;
                return Ok(Root {
                    exe_dir: root.clone(),
                    root,
                    portable: true,
                });
            }
        }
        if exe_dir.join("portable.flag").exists() {
            return Ok(Root {
                exe_dir: exe_dir.clone(),
                root: exe_dir,
                portable: true,
            });
        }
        let Ok(appdata) = std::env::var("APPDATA") else {
            bail!(tr!("store.appdata_is_not_set"))
        };
        // The folder keeps the launcher's first name, so an upgrade finds its data.
        let root = PathBuf::from(appdata).join("playthrough-launcher");
        std::fs::create_dir_all(&root)?;
        Ok(Root {
            exe_dir,
            root,
            portable: false,
        })
    }

    pub fn config_path(&self) -> PathBuf {
        self.root.join("config.json")
    }

    /// Resolve a stored path: relative ones are relative to the launcher's folder.
    pub fn resolve(&self, stored: &str) -> PathBuf {
        let p = PathBuf::from(stored.trim());
        if p.is_absolute() {
            p
        } else {
            self.exe_dir.join(
                stored
                    .trim()
                    .trim_start_matches(".\\")
                    .trim_start_matches("./"),
            )
        }
    }

    /// Path as stored: relative to the launcher's folder when portable and inside it.
    pub fn store(&self, path: &str) -> String {
        let path = path.trim();
        if path.is_empty() || !self.portable {
            return path.to_string();
        }
        let p = PathBuf::from(path);
        match p.strip_prefix(&self.exe_dir) {
            Ok(rel) if p.is_absolute() => format!(".\\{}", rel.display()),
            _ => path.to_string(),
        }
    }

    /// Write the shipped data files the first time, never over the user's copies.
    pub fn ensure_defaults(&self) -> Result<()> {
        for (name, text) in [
            (
                "layer_kinds.json",
                include_str!("../defaults/layer_kinds.json"),
            ),
            ("chapters.json", include_str!("../defaults/chapters.json")),
            ("errors.json", include_str!("../defaults/errors.json")),
        ] {
            let p = self.root.join(name);
            if !p.exists() {
                crate::util::atomic_write(&p, text.as_bytes(), false)?;
            } else if name != "chapters.json" {
                // layer_kinds.json and errors.json: a newer shipped file replaces an older one
                // (the old one is kept as <name>.v<N>.bak).
                let shipped: serde_json::Value = serde_json::from_str(text)?;
                let old: Option<serde_json::Value> = crate::util::read_json(&p).ok();
                let ver =
                    |v: &serde_json::Value| v.get("version").and_then(|x| x.as_u64()).unwrap_or(0);
                if let Some(old) = old {
                    if ver(&old) < ver(&shipped) {
                        let _ =
                            std::fs::copy(&p, self.root.join(format!("{name}.v{}.bak", ver(&old))));
                        let mut new = shipped.clone();
                        if name == "layer_kinds.json" && keep_done_lines(&old, &mut new) {
                            crate::util::write_json(&p, &new, false)?;
                        } else {
                            crate::util::atomic_write(&p, text.as_bytes(), false)?;
                        }
                        crate::log(
                            self,
                            &format!(
                                "{name}: version {} replaced by the shipped version {} (old copy kept as {name}.v{}.bak)",
                                ver(&old),
                                ver(&shipped),
                                ver(&old)
                            ),
                        );
                    }
                }
            } else {
                // A newer shipped list replaces an older one, keeping what the user assigned.
                let shipped: crate::chapters::Chapters = serde_json::from_str(text)?;
                if let Ok(old) = crate::chapters::Chapters::load(&p) {
                    if old.version < shipped.version {
                        let _ = std::fs::copy(
                            &p,
                            self.root
                                .join(format!("chapters.v{}.json.bak", old.version)),
                        );
                        crate::chapters::Chapters::upgrade(&old, &shipped).save(&p)?;
                    }
                }
            }
        }
        for d in ["profiles", "schemas", "logs", "_to_delete"] {
            std::fs::create_dir_all(self.root.join(d))?;
        }
        Ok(())
    }
}

/// Completion lines of an older layer_kinds.json (any kind's preload `doneLine`, the user's
/// own included) are kept beside the new shipped lines, so an edited line still counts.
/// True when something was kept.
fn keep_done_lines(old: &serde_json::Value, new: &mut serde_json::Value) -> bool {
    let mut kept = false;
    let Some(kinds) = old.get("kinds").and_then(|k| k.as_object()) else {
        return false;
    };
    for (id, k) in kinds {
        let lines: Vec<String> = match k.pointer("/preload/doneLine") {
            Some(serde_json::Value::String(s)) => vec![s.clone()],
            Some(serde_json::Value::Array(a)) => a
                .iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect(),
            _ => continue,
        };
        let Some(pre) = new
            .pointer_mut(&format!("/kinds/{id}/preload"))
            .and_then(|p| p.as_object_mut())
        else {
            continue;
        };
        let mut have: Vec<String> = match pre.get("doneLine") {
            Some(serde_json::Value::String(s)) => vec![s.clone()],
            Some(serde_json::Value::Array(a)) => a
                .iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect(),
            _ => vec![],
        };
        for l in lines {
            if !l.is_empty() && !have.contains(&l) {
                have.push(l);
                kept = true;
            }
        }
        pre.insert("doneLine".into(), serde_json::json!(have));
    }
    kept
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Install {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub exe: String,
    pub cache_dir: String,
    pub shader_replace: String,
    pub dlss_path: String,
    pub streamline_dir: String,
    pub sdl_path: String,
    /// The DLSS 5 / ReShade folder; empty = `dlss5\` beside the exe.
    pub dlss5_dir: String,
    pub console: String,
    /// `NAME=value` lines.
    pub extra_env: Vec<String>,
    /// Launch option key → choice value; missing or empty = the layer's default.
    pub options: std::collections::BTreeMap<String, String>,
    /// The layer's own data folder (its untouched settings.ini and other files it writes on a
    /// first start; never saves); empty = `layers\<id>\data` in the launcher's folder.
    pub data_dir: String,
    /// Runtime component id (runtimes.json) → the folder its files are in; empty = automatic.
    pub file_dirs: std::collections::BTreeMap<String, String>,
    /// Runtime component id → a folder beside the exe its files are copied into before each
    /// Play or Preload (for a layer that only looks there); empty = the layer is told where.
    pub file_copy: std::collections::BTreeMap<String, String>,
    /// Extra arguments for the layer (before `--`) and for the game (after `--`).
    pub args: Vec<String>,
    pub game_args: Vec<String>,
    /// The preload the Preload button runs (a `preloadModes` id); empty = the kind's first.
    pub preload_mode: String,
    /// Other ini files the layer writes (path inside the data folder) → key → this layer's value.
    pub ini_values: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
    /// Names of the every-layer lines this layer doesn't take.
    pub global_off: Vec<String>,
    /// A log file the layer writes itself, read for frame rates when the session log has none.
    pub own_log: String,
    /// Values for variables found in the layer (docs, help, exe): name → value.
    pub found_env: std::collections::BTreeMap<String, String>,
}

/// One line of the settings passed to every layer.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GlobalVar {
    /// `NAME=value`.
    pub line: String,
    pub on: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub version: u32,
    pub installs: Vec<Install>,
    pub default_install: String,
    pub game_dir: String,
    pub game_exe_name: String,
    pub players_root: String,
    pub backup_keep: usize,
    pub current_player: String,
    pub default_profile: String,
    pub save_manager_dir: String,
    pub theme: String,
    /// Optional shared folder for player sync; empty = sync off.
    pub sync_folder: String,
    /// This PC's name as other PCs see it.
    pub machine_name: String,
    /// Random id of this PC; regenerated when the folder moves to another computer.
    pub machine_id: String,
    pub machine_host: String,
    /// FPS and frame time in the run view.
    pub show_fps: bool,
    /// Minimize while playing; the launcher stays idle until the game exits.
    pub minimize_while_playing: bool,
    /// PC check id → run before Play. A check missing here uses its default (on, except the
    /// ones that need administrator rights).
    pub checks_before_play: std::collections::BTreeMap<String, bool>,
    /// "Find installs next to the launcher" also looks one folder further up.
    pub find_installs_wider: bool,
    /// `NAME=value` lines passed to every layer (a layer can opt out of each).
    pub global_env: Vec<GlobalVar>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            version: 1,
            installs: vec![],
            default_install: String::new(),
            game_dir: String::new(),
            game_exe_name: "game_scarlett_master.exe".into(),
            players_root: ".\\players".into(),
            backup_keep: 60,
            current_player: String::new(),
            default_profile: String::new(),
            save_manager_dir: String::new(),
            theme: "dark".into(),
            sync_folder: String::new(),
            machine_name: String::new(),
            machine_id: String::new(),
            machine_host: String::new(),
            show_fps: true,
            minimize_while_playing: false,
            checks_before_play: Default::default(),
            find_installs_wider: false,
            global_env: vec![],
        }
    }
}

impl Config {
    pub fn load(root: &Root) -> Result<Config> {
        let p = root.config_path();
        if !p.exists() {
            return Ok(Config::default());
        }
        let c: Config = read_json(&p)?;
        c.note_dlss5_dirs(root);
        Ok(c)
    }

    pub fn save(&self, root: &Root) -> Result<()> {
        self.note_dlss5_dirs(root);
        write_json(&root.config_path(), self, true)
    }

    /// Tells `dlss5` which layers keep their DLSS 5 files somewhere of their own.
    pub fn note_dlss5_dirs(&self, root: &Root) {
        crate::dlss5::set_dirs(
            self.installs
                .iter()
                .filter(|i| !i.dlss5_dir.trim().is_empty() && !i.exe.trim().is_empty())
                .map(|i| (root.resolve(&i.exe), root.resolve(&i.dlss5_dir)))
                .collect(),
        );
    }

    pub fn players_root(&self, root: &Root) -> PathBuf {
        if self.players_root.trim().is_empty() {
            root.root.join("players")
        } else if Path::new(self.players_root.trim()).is_absolute() {
            PathBuf::from(self.players_root.trim())
        } else {
            // Relative players roots live beside config.json.
            root.root.join(
                self.players_root
                    .trim()
                    .trim_start_matches(".\\")
                    .trim_start_matches("./"),
            )
        }
    }

    pub fn install(&self, id: &str) -> Option<&Install> {
        self.installs.iter().find(|i| i.id == id)
    }

    /// The every-layer lines this layer takes, as (name, value), with a `LARP_` name moved to
    /// the layer's own prefix (`LARP_RT` → `DARNER_RT`).
    pub fn global_env_for(&self, inst: &Install, prefix: &str) -> Vec<(String, String)> {
        self.global_env
            .iter()
            .filter(|g| g.on)
            .filter_map(|g| {
                let (k, v) = g.line.split_once('=')?;
                let k = k.trim();
                if k.is_empty() || inst.global_off.iter().any(|o| o.eq_ignore_ascii_case(k)) {
                    return None;
                }
                let name = match k.strip_prefix("LARP_") {
                    Some(rest) if !prefix.eq_ignore_ascii_case("LARP") => format!("{prefix}_{rest}"),
                    _ => k.to_string(),
                };
                Some((name, v.trim().to_string()))
            })
            .collect()
    }
}

impl Root {
    /// A layer's own data folder: its setting, else `layers\<id>\data` here.
    pub fn layer_data(&self, inst: &Install) -> PathBuf {
        if inst.data_dir.trim().is_empty() {
            self.root.join("layers").join(&inst.id).join("data")
        } else {
            self.resolve(&inst.data_dir)
        }
    }
}

#[cfg(test)]
mod upgrade_tests {
    use super::*;

    #[test]
    fn older_kinds_and_errors_files_are_replaced_and_kept() {
        let t = tempfile::tempdir().unwrap();
        let root = Root {
            exe_dir: t.path().into(),
            root: t.path().into(),
            portable: true,
        };
        std::fs::write(
            t.path().join("layer_kinds.json"),
            r#"{"version":1,"kinds":{}}"#,
        )
        .unwrap();
        std::fs::write(
            t.path().join("errors.json"),
            r#"{"version":9,"entries":[]}"#,
        )
        .unwrap();
        root.ensure_defaults().unwrap();
        let kinds = std::fs::read_to_string(t.path().join("layer_kinds.json")).unwrap();
        assert!(kinds.contains("launchOptions"), "upgraded");
        assert!(t.path().join("layer_kinds.json.v1.bak").is_file());
        let errors = std::fs::read_to_string(t.path().join("errors.json")).unwrap();
        assert!(
            errors.contains(r#""version":9"#),
            "a newer user file is left alone"
        );
        // Running again changes nothing.
        root.ensure_defaults().unwrap();
        assert_eq!(
            std::fs::read_to_string(t.path().join("layer_kinds.json")).unwrap(),
            kinds
        );
    }

    #[test]
    fn done_lines_of_an_older_kinds_file_are_kept() {
        let old = serde_json::json!({"version": 5, "kinds": {"vodka": {"preload": {"doneLine": "my own line"}}}});
        let mut new: serde_json::Value =
            serde_json::from_str(include_str!("../defaults/layer_kinds.json")).unwrap();
        assert!(keep_done_lines(&old, &mut new));
        let lines = new.pointer("/kinds/vodka/preload/doneLine").unwrap();
        assert_eq!(lines.as_array().unwrap().len(), 3);
        // The old shipped line is already in the new list: nothing to keep.
        let old = serde_json::json!({"version": 5, "kinds": {"vodka": {"preload": {"doneLine": "pipelines: every queued one is made"}}}});
        let mut new: serde_json::Value =
            serde_json::from_str(include_str!("../defaults/layer_kinds.json")).unwrap();
        assert!(!keep_done_lines(&old, &mut new));
    }
}
