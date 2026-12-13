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
            bail!("APPDATA is not set")
        };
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
            } else if name == "chapters.json" {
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
    pub console: String,
    /// `NAME=value` lines.
    pub extra_env: Vec<String>,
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
        }
    }
}

impl Config {
    pub fn load(root: &Root) -> Result<Config> {
        let p = root.config_path();
        if !p.exists() {
            return Ok(Config::default());
        }
        read_json(&p)
    }

    pub fn save(&self, root: &Root) -> Result<()> {
        write_json(&root.config_path(), self, true)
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
}
