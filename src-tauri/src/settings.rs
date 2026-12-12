//! Per-install settings schema cache and the write-before-launch / read-after-exit steps (spec 6).
use crate::ini::{self, Change, Schema};
use crate::model::{Player, PlayerPaths, effective};
use crate::store::{Config, Install, Root};
use crate::util::{atomic_write, read_json, read_text, sha256_file, write_json};
use anyhow::{Result, bail};
use std::path::{Path, PathBuf};

pub fn schema_path(root: &Root, install_id: &str) -> PathBuf {
    root.root.join("schemas").join(format!("{install_id}.json"))
}

pub fn build_schema(root: &Root, inst: &Install, source: &Path) -> Result<Schema> {
    let text = read_text(source)?;
    let (sections, keys) = ini::parse_schema(&text);
    if keys.is_empty() {
        bail!("{} has no `key = value` lines", source.display());
    }
    let exe = root.resolve(&inst.exe);
    Ok(Schema {
        version: 1,
        install_id: inst.id.clone(),
        exe_sha256: sha256_file(&exe).unwrap_or_default(),
        source: source.display().to_string(),
        sections,
        keys,
        template: text,
    })
}

pub fn set_source(root: &Root, inst: &Install, source: &Path) -> Result<Schema> {
    let s = build_schema(root, inst, source)?;
    write_json(&schema_path(root, &inst.id), &s, false)?;
    Ok(s)
}

/// The cached schema; re-read from its source file when the exe was rebuilt and the source still exists.
pub fn load(root: &Root, inst: &Install) -> Option<Schema> {
    let cached: Schema = read_json(&schema_path(root, &inst.id)).ok()?;
    let exe_hash = sha256_file(&root.resolve(&inst.exe)).unwrap_or_default();
    if !exe_hash.is_empty() && cached.exe_sha256 != exe_hash {
        let src = PathBuf::from(&cached.source);
        if src.is_file() {
            if let Ok(s) = set_source(root, inst, &src) {
                return Some(s);
            }
        }
    }
    Some(cached)
}

pub fn write_before_launch(
    root: &Root,
    cfg: &Config,
    inst: &Install,
    player: &Player,
) -> Result<()> {
    let pp = PlayerPaths::new(&cfg.players_root(root), &player.id);
    let mut schema = load(root, inst);
    if schema.is_none() && pp.settings_ini().is_file() {
        schema = set_source(root, inst, &pp.settings_ini()).ok();
    }
    let Some(schema) = schema else {
        crate::log(
            root,
            &format!(
                "no settings schema for {} yet: the layer writes its own settings.ini",
                inst.name
            ),
        );
        return Ok(());
    };
    let (_, values) = effective(root, cfg, player);
    let text = ini::render(&schema, &values);
    atomic_write(&pp.settings_ini(), text.as_bytes(), false)?;
    atomic_write(&pp.settings_launcher_ini(), text.as_bytes(), false)?;
    Ok(())
}

/// Keys the game changed while playing (F10), compared with what the launcher wrote.
pub fn after_exit(
    root: &Root,
    cfg: &Config,
    inst: &Install,
    player: &Player,
) -> Result<Vec<Change>> {
    let pp = PlayerPaths::new(&cfg.players_root(root), &player.id);
    if !pp.settings_ini().is_file() {
        return Ok(vec![]);
    }
    if !schema_path(root, &inst.id).exists() {
        // First run of this install: the layer just wrote its defaults with the comment blocks.
        let _ = set_source(root, inst, &pp.settings_ini());
    }
    if !pp.settings_launcher_ini().is_file() {
        return Ok(vec![]);
    }
    Ok(ini::diff(
        &read_text(&pp.settings_launcher_ini())?,
        &read_text(&pp.settings_ini())?,
    ))
}
