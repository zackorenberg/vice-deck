//! Per-install settings schema cache and the write-before-launch / read-after-exit steps (spec 6).
use crate::ini::{self, Change, Schema};
use crate::model::{Player, PlayerPaths, effective};
use crate::store::{Config, Install, Root};
use crate::util::{atomic_write, read_json, read_text, sha256_file, write_json};
use anyhow::{Result, bail};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The settings.ini key a layer also takes the output size as (larp 1.3 and later: F10 →
/// Picture → Resolution). VODKA takes the size at launch alone (`LARP_RESOLUTION`).
pub const RESOLUTION: &str = "resolution";

fn keys_of(text: &str) -> BTreeSet<String> {
    ini::read_values(text).into_keys().collect()
}

/// A settings.ini the layer wrote that has every key the schema has and more (a layer's newer
/// keys, or a schema first read from another layer's file in the shared data folder): the
/// schema is read again from it, so the launcher stops leaving those keys out.
fn refresh_from(root: &Root, inst: &Install, schema: &Schema, file: &Path) -> Option<Schema> {
    let text = read_text(file).ok()?;
    let have = keys_of(&text);
    let known: BTreeSet<String> = schema.keys.iter().map(|k| k.key.clone()).collect();
    if have.is_superset(&known) && have.len() > known.len() {
        set_source(root, inst, file).ok()
    } else {
        None
    }
}

/// The settings files the layer keeps beside its exe when it runs on its own (portable:
/// `<exe dir>\data\<title>\settings.ini`, or one folder up for a `target\release` build).
fn own_files(root: &Root, inst: &Install) -> Vec<PathBuf> {
    let exe = root.resolve(&inst.exe);
    let mut v = vec![];
    for base in exe.ancestors().skip(1).take(3) {
        if let Ok(rd) = std::fs::read_dir(base.join("data")) {
            for e in rd.flatten() {
                let f = e.path().join("settings.ini");
                if f.is_file() {
                    v.push(f);
                }
            }
        }
        if let Ok(rd) = std::fs::read_dir(base.join("portable").join("data")) {
            for e in rd.flatten() {
                let f = e.path().join("settings.ini");
                if f.is_file() {
                    v.push(f);
                }
            }
        }
    }
    v
}

pub fn schema_path(root: &Root, install_id: &str) -> PathBuf {
    root.root.join("schemas").join(format!("{install_id}.json"))
}

pub fn build_schema(root: &Root, inst: &Install, source: &Path) -> Result<Schema> {
    let text = read_text(source)?;
    let (sections, keys) = ini::parse_schema(&text);
    if keys.is_empty() {
        bail!(tr!(
            "settings.has_no_key_value_lines",
            a0 = source.display()
        ));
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
    let cached = load_cached(root, inst)?;
    for f in own_files(root, inst) {
        if let Some(s) = refresh_from(root, inst, &cached, &f) {
            return Some(s);
        }
    }
    Some(cached)
}

fn load_cached(root: &Root, inst: &Install) -> Option<Schema> {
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

/// Writes the player's settings.ini for a run. `resolution` is the run's Resolution launch
/// option: when the layer has it as a setting too, it goes into settings.ini (where F10 can
/// change it, and a change comes back as any other) unless a setting already names a size,
/// and the result is true so the run leaves `LARP_RESOLUTION` out (it would win over F10).
pub fn write_before_launch(
    root: &Root,
    cfg: &Config,
    inst: &Install,
    player: &Player,
    resolution: Option<&str>,
) -> Result<bool> {
    let pp = PlayerPaths::new(&cfg.players_root(root), &player.id);
    let mut schema = load(root, inst);
    // The player's settings.ini is taken as this layer's list only when a layer wrote it: the
    // player's data folder is shared by every layer, and a file the launcher wrote from another
    // layer's list (still the same as settings.launcher.ini) would give this one that layer's keys.
    if schema.is_none() && pp.settings_ini().is_file() && !written_by_launcher(&pp) {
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
        return Ok(false);
    };
    let (_, mut values) = effective(root, cfg, player);
    let in_ini = schema.keys.iter().any(|k| k.key == RESOLUTION);
    if let (true, Some(r)) = (in_ini, resolution) {
        let set = values
            .get(RESOLUTION)
            .is_some_and(|v| !v.is_empty() && v != "default");
        if !set {
            values.insert(RESOLUTION.into(), r.into());
        }
    }
    let text = ini::render(&schema, &values);
    atomic_write(&pp.settings_ini(), text.as_bytes(), false)?;
    atomic_write(&pp.settings_launcher_ini(), text.as_bytes(), false)?;
    Ok(in_ini)
}

fn written_by_launcher(pp: &PlayerPaths) -> bool {
    match (
        read_text(&pp.settings_ini()),
        read_text(&pp.settings_launcher_ini()),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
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
    match load_cached(root, inst) {
        // First run of this install: the layer just wrote its defaults with the comment blocks.
        None => {
            let _ = set_source(root, inst, &pp.settings_ini());
        }
        // The layer added keys the schema lacks (F10 writes a missing key at its section's end).
        Some(s) => {
            let _ = refresh_from(root, inst, &s, &pp.settings_ini());
        }
    }
    if !pp.settings_launcher_ini().is_file() {
        return Ok(vec![]);
    }
    Ok(ini::diff(
        &read_text(&pp.settings_launcher_ini())?,
        &read_text(&pp.settings_ini())?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const VODKA: &str =
        "[picture]\r\n; Frame-rate cap. Values: default, 30, 60.\r\nframe_rate = default\r\n";
    const LARP: &str = "[picture]\r\n; Resolution. Values: default, 2560x1440, 1920x1080.\r\nresolution = default\r\n; Frame-rate cap. Values: default, 30, 60.\r\nframe_rate = default\r\n";

    #[test]
    fn resolution_goes_into_settings_ini_where_the_layer_has_it() {
        let t = tempfile::tempdir().unwrap();
        let root = Root {
            exe_dir: t.path().into(),
            root: t.path().into(),
            portable: true,
        };
        let cfg = Config::default();
        let lx = t.path().join("larp").join("larp.exe");
        std::fs::create_dir_all(lx.parent().unwrap()).unwrap();
        std::fs::write(&lx, b"exe").unwrap();
        let inst = Install {
            id: "larp".into(),
            exe: lx.display().to_string(),
            ..Default::default()
        };
        let player = Player {
            id: "p".into(),
            ..Default::default()
        };
        let pp = PlayerPaths::new(&cfg.players_root(&root), "p");
        std::fs::create_dir_all(pp.title()).unwrap();
        // The schema was first read from VODKA's file in the shared data folder.
        std::fs::write(pp.settings_ini(), VODKA).unwrap();
        set_source(&root, &inst, &pp.settings_ini()).unwrap();
        assert!(!write_before_launch(&root, &cfg, &inst, &player, Some("1920x1080")).unwrap());
        // larp's own portable data folder has the fuller file: the schema is read from it.
        let own = lx.parent().unwrap().join("data").join("7952987A");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("settings.ini"), LARP).unwrap();
        assert!(write_before_launch(&root, &cfg, &inst, &player, Some("1920x1080")).unwrap());
        let text = read_text(&pp.settings_ini()).unwrap();
        assert!(text.contains("resolution = 1920x1080"), "{text}");
        // A size saved from F10 (a player override) wins over the launch option.
        let mut p2 = player.clone();
        p2.overrides.insert("resolution".into(), "2560x1440".into());
        write_before_launch(&root, &cfg, &inst, &p2, Some("1920x1080")).unwrap();
        assert!(
            read_text(&pp.settings_ini())
                .unwrap()
                .contains("resolution = 2560x1440")
        );
        // No launch option: the layer's default.
        write_before_launch(&root, &cfg, &inst, &player, None).unwrap();
        assert!(
            read_text(&pp.settings_ini())
                .unwrap()
                .contains("resolution = default")
        );
    }

    #[test]
    fn a_new_layer_does_not_take_the_list_the_launcher_wrote_for_another() {
        let t = tempfile::tempdir().unwrap();
        let root = Root {
            exe_dir: t.path().into(),
            root: t.path().into(),
            portable: true,
        };
        let cfg = Config::default();
        let mk = |id: &str| {
            let x = t.path().join(id).join("vodka.exe");
            std::fs::create_dir_all(x.parent().unwrap()).unwrap();
            std::fs::write(&x, id).unwrap();
            Install {
                id: id.into(),
                kind: "vodka".into(),
                exe: x.display().to_string(),
                ..Default::default()
            }
        };
        let (a, b) = (mk("a"), mk("b"));
        let player = Player {
            id: "p".into(),
            ..Default::default()
        };
        let pp = PlayerPaths::new(&cfg.players_root(&root), "p");
        std::fs::create_dir_all(pp.title()).unwrap();
        // Layer a's list came from larp's file; the launcher writes the player's file from it.
        let larp = t.path().join("larp.ini");
        std::fs::write(&larp, LARP).unwrap();
        set_source(&root, &a, &larp).unwrap();
        assert!(write_before_launch(&root, &cfg, &a, &player, Some("1920x1080")).unwrap());
        // Layer b has no list yet: it doesn't inherit a's (and larp's Resolution key).
        assert!(!write_before_launch(&root, &cfg, &b, &player, Some("1920x1080")).unwrap());
        assert!(load(&root, &b).is_none());
        // Once a layer itself wrote the file, it is taken.
        std::fs::write(pp.settings_ini(), VODKA).unwrap();
        assert!(!write_before_launch(&root, &cfg, &b, &player, Some("1920x1080")).unwrap());
        assert!(load(&root, &b).is_some_and(|s| !s.keys.iter().any(|k| k.key == RESOLUTION)));
    }

    #[test]
    fn a_key_the_layer_adds_after_a_run_joins_the_schema() {
        let t = tempfile::tempdir().unwrap();
        let root = Root {
            exe_dir: t.path().into(),
            root: t.path().into(),
            portable: true,
        };
        let cfg = Config::default();
        let inst = Install {
            id: "larp".into(),
            exe: t.path().join("none.exe").display().to_string(),
            ..Default::default()
        };
        let player = Player {
            id: "p".into(),
            ..Default::default()
        };
        let pp = PlayerPaths::new(&cfg.players_root(&root), "p");
        std::fs::create_dir_all(pp.title()).unwrap();
        std::fs::write(pp.settings_ini(), VODKA).unwrap();
        set_source(&root, &inst, &pp.settings_ini()).unwrap();
        write_before_launch(&root, &cfg, &inst, &player, None).unwrap();
        // F10 set a size: larp wrote the key at its section's end.
        std::fs::write(
            pp.settings_ini(),
            format!("{VODKA}resolution = 1920x1080\r\n"),
        )
        .unwrap();
        let ch = after_exit(&root, &cfg, &inst, &player).unwrap();
        assert_eq!(ch.len(), 1);
        assert_eq!(ch[0].after.as_deref(), Some("1920x1080"));
        assert!(
            load(&root, &inst)
                .unwrap()
                .keys
                .iter()
                .any(|k| k.key == RESOLUTION)
        );
    }
}
