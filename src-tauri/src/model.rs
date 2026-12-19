//! Players (spec 4) and settings profiles (spec 6.1).
use crate::store::{Config, Root, TITLE_ID};
use crate::util::{now_iso, read_json, slugify, write_json};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Player {
    pub version: u32,
    pub id: String,
    pub name: String,
    pub color: String,
    /// Profile id; empty = the global default profile.
    pub profile: String,
    pub overrides: BTreeMap<String, String>,
    /// Install id; empty = the global default install.
    pub install: String,
    /// `series-x`, `series-s` or empty (the install's).
    pub console: String,
    pub locked: bool,
    pub created: String,
    pub last_played: String,
    pub last_summary: String,
    /// Backup zip names the user pinned (never pruned).
    pub pinned_backups: Vec<String>,
    /// Library entry id → note / pinned.
    pub notes: BTreeMap<String, String>,
    pub pinned_saves: Vec<String>,
    /// Shared-player id in the sync folder; empty = not synced.
    pub sync_id: String,
    /// Also copy this player's archived saves into the save manager's library folder.
    pub copy_to_save_manager: bool,
    /// Launch option key → choice value; empty = the install's.
    pub options: BTreeMap<String, String>,
    /// Native mods: "" the install's (its mods folder), "player" this player's own mods folder,
    /// "off" none.
    pub mods: String,
    /// Keep larp's own save folder (%LOCALAPPDATA%\larp\data) in step with this player.
    pub sync_larp_folder: bool,
}

impl Default for Player {
    fn default() -> Self {
        Player {
            version: 1,
            id: String::new(),
            name: String::new(),
            color: "#4f8cff".into(),
            profile: String::new(),
            overrides: BTreeMap::new(),
            install: String::new(),
            console: String::new(),
            locked: false,
            created: String::new(),
            last_played: String::new(),
            last_summary: String::new(),
            pinned_backups: vec![],
            notes: BTreeMap::new(),
            pinned_saves: vec![],
            sync_id: String::new(),
            copy_to_save_manager: false,
            sync_larp_folder: false,
            options: BTreeMap::new(),
            mods: String::new(),
        }
    }
}

pub struct PlayerPaths {
    pub dir: PathBuf,
}

impl PlayerPaths {
    pub fn new(players_root: &Path, id: &str) -> Self {
        PlayerPaths {
            dir: players_root.join(id),
        }
    }
    pub fn json(&self) -> PathBuf {
        self.dir.join("player.json")
    }
    pub fn data(&self) -> PathBuf {
        self.dir.join("data")
    }
    pub fn title(&self) -> PathBuf {
        self.data().join(TITLE_ID)
    }
    pub fn saves(&self) -> PathBuf {
        self.title().join("saves")
    }
    pub fn settings_ini(&self) -> PathBuf {
        self.title().join("settings.ini")
    }
    pub fn settings_launcher_ini(&self) -> PathBuf {
        self.title().join("settings.launcher.ini")
    }
    pub fn bindings(&self) -> PathBuf {
        self.data().join("bindings.ini")
    }
    pub fn library(&self) -> PathBuf {
        self.dir.join("library")
    }
    pub fn backups(&self) -> PathBuf {
        self.dir.join("backups")
    }
    pub fn logs(&self) -> PathBuf {
        self.dir.join("logs")
    }
    pub fn mods(&self) -> PathBuf {
        self.dir.join("mods")
    }
    pub fn history(&self) -> PathBuf {
        self.dir.join("history.jsonl")
    }
    pub fn ensure(&self) -> Result<()> {
        for d in [
            self.saves(),
            self.title().join("storage"),
            self.library(),
            self.backups(),
            self.logs(),
        ] {
            fs::create_dir_all(d)?;
        }
        Ok(())
    }
}

pub fn list_players(players_root: &Path) -> Vec<Player> {
    let mut out: Vec<Player> = fs::read_dir(players_root)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| read_json::<Player>(&e.path().join("player.json")).ok())
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| a.created.cmp(&b.created));
    out
}

pub fn load_player(players_root: &Path, id: &str) -> Result<Player> {
    let p = PlayerPaths::new(players_root, id);
    if !p.json().exists() {
        bail!(tr!("model.no_player", id = id));
    }
    read_json(&p.json())
}

pub fn save_player(players_root: &Path, p: &Player) -> Result<()> {
    write_json(&PlayerPaths::new(players_root, &p.id).json(), p, true)
}

/// New player with a unique id never used before (also not by a player moved to `_to_delete`).
pub fn create_player(root: &Root, cfg: &Config, name: &str) -> Result<Player> {
    let name = name.trim();
    if name.is_empty() {
        bail!(tr!("model.a_player_needs_a_name"));
    }
    let players_root = cfg.players_root(root);
    fs::create_dir_all(&players_root)?;
    let base = slugify(name);
    let retired: Vec<String> = fs::read_dir(root.root.join("_to_delete"))
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    let used = |id: &str| {
        players_root.join(id).exists() || retired.iter().any(|r| r.starts_with(&format!("{id}-2")))
    };
    let mut id = base.clone();
    let mut n = 2;
    while used(&id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    let player = Player {
        id: id.clone(),
        name: name.to_string(),
        created: now_iso(),
        ..Default::default()
    };
    PlayerPaths::new(&players_root, &id).ensure()?;
    save_player(&players_root, &player)?;
    Ok(player)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Profile {
    pub version: u32,
    pub id: String,
    pub name: String,
    pub values: BTreeMap<String, String>,
    /// Launch options (DLSS 5 among them) this profile sets: above the install's, below a
    /// player's own. Empty values are ignored.
    pub options: BTreeMap<String, String>,
    /// The ReShade profile DLSS 5 runs use with this profile; empty = the install's own setup.
    pub reshade: String,
    /// Where it came from, shown in the list (a preset's name, an imported file).
    pub about: String,
    /// The layer's other ini files (path inside the data folder) → key → this profile's value.
    pub ini_values: BTreeMap<String, BTreeMap<String, String>>,
}

pub fn profiles_dir(root: &Root) -> PathBuf {
    root.root.join("profiles")
}

pub fn list_profiles(root: &Root) -> Vec<Profile> {
    let mut v: Vec<Profile> = fs::read_dir(profiles_dir(root))
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
                .filter_map(|e| read_json::<Profile>(&e.path()).ok())
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    v
}

/// The profile option that picks the console ("series-x" or "series-s"); the player's own
/// console wins over it, and it wins over the install's.
pub const CONSOLE_KEY: &str = "console";

pub fn save_profile(root: &Root, p: &mut Profile) -> Result<()> {
    if p.name.trim().is_empty() {
        bail!(tr!("model.a_profile_needs_a_name"));
    }
    p.version = 1;
    if p.id.is_empty() {
        let base = slugify(&p.name);
        let mut id = base.clone();
        let mut n = 2;
        while profiles_dir(root).join(format!("{id}.json")).exists() {
            id = format!("{base}-{n}");
            n += 1;
        }
        p.id = id;
    }
    write_json(&profiles_dir(root).join(format!("{}.json", p.id)), p, true)
}

/// Effective settings for a player: overrides over the player's profile (or the default profile).
pub fn effective(
    root: &Root,
    cfg: &Config,
    player: &Player,
) -> (Option<Profile>, BTreeMap<String, String>) {
    let pid = if player.profile.is_empty() {
        &cfg.default_profile
    } else {
        &player.profile
    };
    let profile = list_profiles(root).into_iter().find(|p| &p.id == pid);
    let mut v = profile
        .as_ref()
        .map(|p| p.values.clone())
        .unwrap_or_default();
    for (k, val) in &player.overrides {
        v.insert(k.clone(), val.clone());
    }
    (profile, v)
}
