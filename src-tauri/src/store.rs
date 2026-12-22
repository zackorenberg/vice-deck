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
        for name in RETIRED {
            let p = self.root.join(name);
            if p.is_file() {
                let to = free_name(&self.root.join(format!("{name}.old")));
                std::fs::rename(&p, &to)?;
                crate::log(self, &format!("{name} is part of the program now: the old file is kept as {}", to.display()));
            }
        }
        let text = include_str!("../defaults/chapters.json");
        let p = self.root.join("chapters.json");
        if !p.exists() {
            crate::util::atomic_write(&p, text.as_bytes(), false)?;
        } else if let Ok(old) = crate::chapters::Chapters::load(&p) {
            // A newer shipped list replaces an older one, keeping what the user assigned.
            let shipped: crate::chapters::Chapters = serde_json::from_str(text)?;
            if old.version < shipped.version {
                let _ = std::fs::copy(
                    &p,
                    self.root.join(format!("chapters.v{}.json.bak", old.version)),
                );
                crate::chapters::Chapters::upgrade(&old, &shipped).save(&p)?;
            }
        }
        for d in ["profiles", "schemas", "logs", "_to_delete"] {
            std::fs::create_dir_all(self.root.join(d))?;
        }
        Ok(())
    }
}

/// Data files that older versions wrote in the launcher's folder and that are now inside the
/// program (layer types can still be added and changed: see `layer-types\`). They stopped being
/// read when their format moved past version 1, so bringing one back would hide newer options.
const RETIRED: [&str; 2] = ["layer_kinds.json", "errors.json"];

/// SHA-256 (with LF line ends) of every version of those files that shipped.
const SHIPPED: [&str; 12] = [
    "b3cccaa8b1d3e7e55cca13527c0a2847907cef9063dff33dbcf77aff5bfcd593",
    "ab65159ed056b84e00456cc305823da4a3e404a54e46bfed72d393a63471af22",
    "359d4a83ed3bf1dc57a3e765f7d2c7a577553896adddf6f35a7da5ec22aa77a7",
    "f8974111ae13688cd758f2c6977bb31a773c8a278d0792de449607de4c80c301",
    "8d2b385c0b046c3afd5bb9b59bfa1e6678f4342329cff7a0ff9016933b250dca",
    "6fe4f33f4098734e4d8d0136cc36eb58a8eaa320380f917b8a956d3db0a4c950",
    "7d5e10634b154004746e04d4718c1a1321b805ad2e7095b49e7515fd6d8f192e",
    "59aecf8c67b6f9c52b35e9fce31eba2b74196bdc2448be6b94f3e80311f09aa6",
    "229f6fbc748c4e7126dff840bd007c3d56414bfe2fd45011d67167c8ce3044b4",
    "88c966800411b5ea20fbb24755311f697b53be0a87c5b71140d192315f5641fa",
    "e24a63865c16103c180f175f3d3b9b1a759757169260d508c3709d0b7964b42a",
    "b06c1ba4782de204244306dd1eabae7c2874eb208210853cee75a0f746188c45",
];

fn free_name(p: &Path) -> PathBuf {
    let mut to = p.to_path_buf();
    let mut n = 2;
    while to.exists() {
        to = crate::util::with_suffix(p, &format!("{n}"));
        n += 1;
    }
    to
}

impl Root {
    /// The set-aside data files that differ from every shipped version: someone edited them.
    pub fn set_aside(&self) -> Vec<String> {
        use sha2::Digest;
        let mut v = vec![];
        for e in std::fs::read_dir(&self.root).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !RETIRED.iter().any(|r| name.starts_with(&format!("{r}.old"))) {
                continue;
            }
            let Ok(text) = crate::util::read_text(&e.path()) else { continue };
            let sha = crate::util::hex(&sha2::Sha256::digest(text.replace("\r\n", "\n")));
            if !SHIPPED.contains(&sha.as_str()) {
                v.push(e.path().display().to_string());
            }
        }
        v.sort();
        v
    }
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
    /// Library (`dlss`, `fsr`...) → `shared`: taken from the libraries folder (`libraries.rs`).
    /// One that isn't here comes from the layer's own folders, as before.
    pub libraries: std::collections::BTreeMap<String, String>,
    /// What those are for this start: library → its folder or file. Never saved.
    #[serde(skip)]
    pub shared: std::collections::BTreeMap<String, PathBuf>,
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
    /// Where layers imported from a zip go; empty = `imported-layers` beside config.json.
    pub imported_layers_dir: String,
    /// `NAME=value` lines passed to every layer (a layer can opt out of each).
    pub global_env: Vec<GlobalVar>,
    /// The folder of the shared libraries; empty = `libraries` beside config.json.
    pub libraries_dir: String,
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
            imported_layers_dir: String::new(),
            global_env: vec![],
            libraries_dir: String::new(),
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
    fn old_data_files_are_set_aside_and_only_edited_ones_are_named() {
        let t = tempfile::tempdir().unwrap();
        let root = Root {
            exe_dir: t.path().into(),
            root: t.path().into(),
            portable: true,
        };
        // As Windows wrote it: CRLF. The shipped text still counts as shipped.
        let shipped = include_str!("../defaults/errors.json").replace("\r\n", "\n").replace('\n', "\r\n");
        std::fs::write(t.path().join("errors.json"), shipped).unwrap();
        std::fs::write(t.path().join("layer_kinds.json"), r#"{"version":4,"kinds":{}}"#).unwrap();
        root.ensure_defaults().unwrap();
        assert!(!t.path().join("layer_kinds.json").exists() && !t.path().join("errors.json").exists());
        assert!(t.path().join("errors.json.old").is_file());
        assert_eq!(root.set_aside(), [t.path().join("layer_kinds.json.old").display().to_string()]);
        // Going back to 1.0 and forward again keeps both.
        std::fs::write(t.path().join("layer_kinds.json"), "{}").unwrap();
        root.ensure_defaults().unwrap();
        root.ensure_defaults().unwrap();
        assert_eq!(root.set_aside().len(), 2);
    }
}
