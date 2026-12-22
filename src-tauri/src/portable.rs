//! Make a portable copy: Vice Deck, the chosen layers, what they found (shaders and pipeline
//! lists, or their whole cache), the pipeline library, the profiles and, if asked, the players,
//! in one folder that runs on another PC. `config.json` there has paths inside the folder
//! (`.\layers\<name>\...`); the game folder is left out (the other PC has its own).
//! Nothing at the source changes; nothing at the destination is overwritten.
use crate::libraries::Take;
use crate::store::{Config, Install, Root};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayerSize {
    pub id: String,
    pub name: String,
    /// The layer's own folder (the exe's), without a cache or data folder inside it.
    pub layer_bytes: u64,
    /// Translated shaders and pipeline lists.
    pub small_bytes: u64,
    /// The whole cache.
    pub cache_bytes: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub layers: Vec<LayerSize>,
    pub library_bytes: u64,
    pub profiles_bytes: u64,
    pub players_bytes: u64,
    /// Shared libraries the layers use: copied with the layers that use them.
    pub shared: Vec<Take>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LayerChoice {
    pub id: String,
    /// `small`, `whole` or `none`.
    pub cache: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Request {
    pub dest: String,
    pub layers: Vec<LayerChoice>,
    pub library: bool,
    pub profiles: bool,
    pub players: bool,
    /// The shared libraries of the chosen layers (`libraries::for_copy`).
    #[serde(skip)]
    pub shared: Vec<Take>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub done: u64,
    pub total: u64,
    pub file: String,
}

/// Inside the cache, what transfers to another PC.
const SMALL: [&str; 1] = ["shaders"];

fn size_of(p: &Path, skip: &[PathBuf]) -> u64 {
    if skip.iter().any(|s| s == p) {
        return 0;
    }
    match fs::metadata(p) {
        Ok(m) if m.is_file() => m.len(),
        Ok(m) if m.is_dir() => fs::read_dir(p)
            .map(|rd| rd.flatten().map(|e| size_of(&e.path(), skip)).sum())
            .unwrap_or(0),
        _ => 0,
    }
}

fn layer_folder(root: &Root, inst: &Install) -> PathBuf {
    root.resolve(&inst.exe).parent().map(Path::to_path_buf).unwrap_or_default()
}

/// Folders inside a layer's own folder that aren't the layer (its cache, data, build output).
fn layer_skips(root: &Root, inst: &Install) -> Vec<PathBuf> {
    let dir = layer_folder(root, inst);
    let mut v = vec![root.resolve(&inst.cache_dir), root.layer_data(inst)];
    for n in ["data", "cache", "logs", "_to_delete", "deps", "build", "incremental", ".fingerprint"] {
        v.push(dir.join(n));
    }
    v.retain(|p| !p.as_os_str().is_empty());
    v
}

fn small_files(cache: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = SMALL.iter().map(|s| cache.join(s)).collect();
    for f in crate::pipelines::LISTS.iter().chain(crate::pipelines::BLOBS.iter()) {
        v.push(cache.join("pipelines").join(f));
    }
    v
}

pub fn plan(root: &Root, cfg: &Config, shared: Vec<Take>) -> Plan {
    let layers = cfg
        .installs
        .iter()
        .map(|i| {
            let cache = root.resolve(&i.cache_dir);
            LayerSize {
                id: i.id.clone(),
                name: i.name.clone(),
                layer_bytes: size_of(&layer_folder(root, i), &layer_skips(root, i)),
                small_bytes: if i.cache_dir.is_empty() {
                    0
                } else {
                    small_files(&cache).iter().map(|p| size_of(p, &[])).sum()
                },
                cache_bytes: if i.cache_dir.is_empty() { 0 } else { size_of(&cache, &[]) },
            }
        })
        .collect();
    Plan {
        layers,
        library_bytes: size_of(&crate::pipelines::library_dir(root), &[]),
        profiles_bytes: size_of(&root.root.join("profiles"), &[])
            + size_of(&crate::reshade::root_dir(&root.root), &[]),
        players_bytes: size_of(&cfg.players_root(root), &[]),
        shared,
    }
}

/// One folder to copy: from, to, and what to leave out.
struct Job {
    from: PathBuf,
    to: PathBuf,
    skip: Vec<PathBuf>,
}

fn copy_job(j: &Job, done: &mut u64, total: u64, tick: &mut dyn FnMut(Progress)) -> Result<()> {
    if j.skip.iter().any(|s| s == &j.from) {
        return Ok(());
    }
    let m = match fs::metadata(&j.from) {
        Ok(m) => m,
        Err(_) => return Ok(()),
    };
    if m.is_file() {
        if j.to.exists() {
            return Ok(());
        }
        if let Some(p) = j.to.parent() {
            fs::create_dir_all(p)?;
        }
        fs::copy(&j.from, &j.to).with_context(|| tr!("io.copying", path = j.from.display()))?;
        *done += m.len();
        tick(Progress { done: *done, total, file: j.from.display().to_string() });
        return Ok(());
    }
    fs::create_dir_all(&j.to)?;
    for e in fs::read_dir(&j.from)?.flatten() {
        copy_job(
            &Job { from: e.path(), to: j.to.join(e.file_name()), skip: j.skip.clone() },
            done,
            total,
            tick,
        )?;
    }
    Ok(())
}

fn folder_name(inst: &Install, taken: &mut Vec<String>) -> String {
    let base = crate::util::slugify(&inst.name);
    let base = if base.is_empty() { inst.id.clone() } else { base };
    let mut n = base.clone();
    let mut k = 2;
    while taken.contains(&n) {
        n = format!("{base}-{k}");
        k += 1;
    }
    taken.push(n.clone());
    n
}

/// Makes the copy. Returns the folder.
pub fn make(root: &Root, cfg: &Config, req: &Request, tick: &mut dyn FnMut(Progress)) -> Result<PathBuf> {
    let dest = PathBuf::from(req.dest.trim());
    if req.dest.trim().is_empty() || !dest.is_absolute() {
        bail!(tr!("portable.pick_a_folder"));
    }
    if dest.join("config.json").exists() || dest.join("vice-deck.exe").exists() {
        bail!(tr!("portable.folder_has_vice_deck", path = dest.display()));
    }
    if dest.starts_with(&root.root) || dest.starts_with(&root.exe_dir) {
        bail!(tr!("portable.folder_inside_this_one"));
    }
    let mut jobs = vec![];
    let mut out = cfg.clone();
    out.installs.clear();
    out.game_dir.clear();
    out.sync_folder.clear();
    out.machine_id.clear();
    out.machine_name.clear();
    out.machine_host.clear();
    out.save_manager_dir.clear();
    out.libraries_dir.clear();
    out.imported_layers_dir.clear();
    out.players_root = ".\\players".into();
    let mut taken = vec![];
    let mut folders = vec![];
    for c in &req.layers {
        let Some(inst) = cfg.install(&c.id) else { continue };
        let name = folder_name(inst, &mut taken);
        let from = layer_folder(root, inst);
        let exe = root.resolve(&inst.exe);
        let rel_exe = exe.strip_prefix(&from).map(Path::to_path_buf).unwrap_or_else(|_| exe.file_name().unwrap_or_default().into());
        let to = dest.join("layers").join(&name);
        jobs.push(Job { from: from.clone(), to: to.clone(), skip: layer_skips(root, inst) });
        folders.push((from.clone(), to));
        let ref_data = root.layer_data(inst);
        jobs.push(Job { from: ref_data, to: dest.join("layers").join(&name).join("_vice-deck-data"), skip: vec![] });
        let mut n = inst.clone();
        n.exe = format!(".\\layers\\{name}\\{}", rel_exe.display());
        n.data_dir = format!(".\\layers\\{name}\\_vice-deck-data");
        let cache = root.resolve(&inst.cache_dir);
        n.cache_dir = if inst.cache_dir.is_empty() { String::new() } else { format!(".\\caches\\{name}") };
        let cache_to = dest.join("caches").join(&name);
        match c.cache.as_str() {
            "whole" if !inst.cache_dir.is_empty() => jobs.push(Job { from: cache, to: cache_to, skip: vec![] }),
            "small" if !inst.cache_dir.is_empty() => {
                for f in small_files(&cache) {
                    let rel = f.strip_prefix(&cache).unwrap().to_path_buf();
                    jobs.push(Job { from: f, to: cache_to.join(rel), skip: vec![] });
                }
            }
            _ => {}
        }
        // Folders elsewhere on this PC don't exist there: back to automatic.
        let inside = |p: &str| p.trim().is_empty() || root.resolve(p).starts_with(&from);
        for f in [&mut n.dlss_path, &mut n.streamline_dir, &mut n.sdl_path, &mut n.dlss5_dir, &mut n.shader_replace, &mut n.own_log] {
            if !inside(f) {
                f.clear();
            } else if !f.trim().is_empty() {
                let r = root.resolve(f);
                *f = format!(".\\layers\\{name}\\{}", r.strip_prefix(&from).unwrap_or(&r).display());
            }
        }
        n.file_dirs.retain(|_, v| inside(v));
        for v in n.file_dirs.values_mut() {
            let r = root.resolve(v);
            *v = format!(".\\layers\\{name}\\{}", r.strip_prefix(&from).unwrap_or(&r).display());
        }
        out.installs.push(n);
    }
    if !out.installs.iter().any(|i| i.id == out.default_install) {
        out.default_install = out.installs.first().map(|i| i.id.clone()).unwrap_or_default();
    }
    let rr = &root.root;
    jobs.push(Job { from: rr.join("chapters.json"), to: dest.join("chapters.json"), skip: vec![] });
    jobs.push(Job { from: crate::typefiles::dir(root), to: crate::typefiles::dir_in(&dest), skip: vec![] });
    jobs.push(Job { from: rr.join("schemas"), to: dest.join("schemas"), skip: vec![] });
    if req.library {
        jobs.push(Job { from: crate::pipelines::library_dir(root), to: dest.join("pipeline-library"), skip: vec![] });
    }
    if req.profiles {
        jobs.push(Job { from: rr.join("profiles"), to: dest.join("profiles"), skip: vec![] });
        jobs.push(Job { from: crate::reshade::root_dir(rr), to: dest.join("reshade-profiles"), skip: vec![rr.join("reshade-profiles").join("_staging")] });
    } else {
        out.default_profile.clear();
    }
    if req.players {
        jobs.push(Job { from: cfg.players_root(root), to: dest.join("players"), skip: vec![] });
    } else {
        out.current_player.clear();
    }
    for s in &req.shared {
        jobs.push(Job { from: s.dir.clone(), to: dest.join("libraries").join(&s.place), skip: s.bad.clone() });
    }
    // The download scripts: the copy may need a library this one lacks.
    jobs.push(Job { from: crate::scripts::dir(&root.exe_dir), to: dest.join("scripts"), skip: vec![] });
    // Last: a folder with the exe is a finished copy.
    let exe = Job { from: std::env::current_exe()?, to: dest.join("vice-deck.exe"), skip: vec![] };
    let total: u64 = jobs.iter().chain([&exe]).map(|j| size_of(&j.from, &j.skip)).sum();
    let mut done = 0;
    fs::create_dir_all(&dest)?;
    for j in &jobs {
        copy_job(j, &mut done, total, tick)?;
    }
    crate::libraries::finish_copy(root, cfg, &dest, &req.shared, &folders)?;
    copy_job(&exe, &mut done, total, tick)?;
    crate::util::atomic_write(&dest.join("portable.flag"), b"", false)?;
    crate::util::write_json(&dest.join("config.json"), &out, false)?;
    crate::log(root, &format!("portable copy made at {} ({} layers, {} MB)", dest.display(), out.installs.len(), total / 1_048_576));
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_has_the_layer_its_shaders_and_relative_paths() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("src");
        let root = Root { exe_dir: src.clone(), root: src.clone(), portable: true };
        let layer = t.path().join("vodka");
        fs::create_dir_all(layer.join("cache")).unwrap();
        fs::write(layer.join("vodka.exe"), b"exe").unwrap();
        fs::create_dir_all(t.path().join("c/shaders")).unwrap();
        fs::create_dir_all(t.path().join("c/pipelines")).unwrap();
        fs::create_dir_all(t.path().join("c/images")).unwrap();
        fs::write(t.path().join("c/shaders/a.bin"), b"s").unwrap();
        fs::write(t.path().join("c/pipelines/drawn-pipelines.txt"), b"x\n").unwrap();
        fs::write(t.path().join("c/images/big.bin"), b"big").unwrap();
        fs::create_dir_all(src.join("profiles")).unwrap();
        fs::write(src.join("profiles/p.json"), b"{}").unwrap();
        let mut cfg = Config::default();
        cfg.installs.push(Install {
            id: "v".into(),
            name: "VODKA 0.8.0".into(),
            exe: layer.join("vodka.exe").display().to_string(),
            cache_dir: t.path().join("c").display().to_string(),
            ..Default::default()
        });
        let dest = t.path().join("out");
        let req = Request {
            dest: dest.display().to_string(),
            layers: vec![LayerChoice { id: "v".into(), cache: "small".into() }],
            profiles: true,
            ..Default::default()
        };
        let p = plan(&root, &cfg, vec![]);
        assert_eq!(p.layers[0].small_bytes, 3);
        make(&root, &cfg, &req, &mut |_| {}).unwrap();
        assert!(dest.join("layers/vodka-0-8-0/vodka.exe").is_file() || dest.join("layers").read_dir().unwrap().count() == 1);
        let out: Config = crate::util::read_json(&dest.join("config.json")).unwrap();
        assert!(out.installs[0].exe.starts_with(".\\layers\\"));
        assert!(out.installs[0].cache_dir.starts_with(".\\caches\\"));
        let cache = dest.join("caches").read_dir().unwrap().next().unwrap().unwrap().path();
        assert!(cache.join("shaders/a.bin").is_file());
        assert!(cache.join("pipelines/drawn-pipelines.txt").is_file());
        assert!(!cache.join("images").exists());
        assert!(dest.join("profiles/p.json").is_file());
        assert!(dest.join("portable.flag").is_file());
        assert!(make(&root, &cfg, &req, &mut |_| {}).is_err());
    }
}
