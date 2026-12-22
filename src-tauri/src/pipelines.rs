//! The pipeline library: every shader pipeline any layer has found while playing, kept in one
//! place (`pipeline-library\` beside config.json), so a new layer's preload can build all of
//! them up front instead of only the ones it has met itself.
//!
//! A layer of a kind with `pipelineLibrary` keeps what it found in `<cache>\pipelines\`: lists
//! (`drawn-pipelines.txt`, `quad-pipelines.txt`, `dispatched-compute.txt`, one pipeline a line)
//! and the descriptions it made them from (`created-pipelines.bin`, `created-shaders.bin`).
//! After each run the lists are merged into the library (new lines added, none removed) and a
//! bigger description file replaces the library's. Copying in does the same the other way,
//! into the layer's cache, and notes where they came from in `seeded-from.txt`. Nothing is
//! deleted: a file that is replaced goes to `_to_delete`.
use crate::store::{Install, Root};
use crate::util::{atomic_write, move_to_delete, now_iso, read_json, read_text, write_json};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

/// The lists, merged line by line.
pub const LISTS: [&str; 3] = ["drawn-pipelines.txt", "quad-pipelines.txt", "dispatched-compute.txt"];
/// The description files: the biggest one is kept.
pub const BLOBS: [&str; 2] = ["created-pipelines.bin", "created-shaders.bin"];

pub fn library_dir(root: &Root) -> PathBuf {
    root.root.join("pipeline-library")
}

/// The layer's own pipelines folder, when it has a cache folder.
pub fn layer_dir(root: &Root, inst: &Install) -> Option<PathBuf> {
    (!inst.cache_dir.trim().is_empty()).then(|| root.resolve(&inst.cache_dir).join("pipelines"))
}

/// Whether a game has been played with this layer, or one the library learned from: a list of
/// the pipelines it drew with is there.
pub fn drawn_known(root: &Root, inst: &Install) -> bool {
    layer_dir(root, inst)
        .into_iter()
        .chain([library_dir(root)])
        .any(|d| size(&d.join(LISTS[0])) > 0)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Source {
    pub layer: String,
    pub time: String,
    /// Pipelines this layer added to the library that it didn't have.
    pub added: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Sources {
    /// By layer id.
    layers: BTreeMap<String, Source>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Library {
    pub folder: String,
    /// Pipelines in the lists.
    pub pipelines: usize,
    pub bytes: u64,
    pub sources: Vec<Source>,
}

fn lines_of(p: &Path) -> Vec<String> {
    read_text(p)
        .map(|t| t.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
        .unwrap_or_default()
}

fn count(dir: &Path) -> usize {
    LISTS.iter().map(|f| lines_of(&dir.join(f)).len()).sum()
}

fn size(p: &Path) -> u64 {
    fs::metadata(p).map(|m| m.len()).unwrap_or(0)
}

/// Adds `from`'s lines that `to` doesn't have to the end of `to`. Returns how many.
fn merge_list(from: &Path, to: &Path) -> Result<usize> {
    let new = lines_of(from);
    if new.is_empty() {
        return Ok(0);
    }
    let mut have = lines_of(to);
    let known: HashSet<String> = have.iter().cloned().collect();
    let before = have.len();
    for l in new {
        if !known.contains(&l) && !have.contains(&l) {
            have.push(l);
        }
    }
    let added = have.len() - before;
    if added > 0 || !to.exists() {
        let mut text = have.join("\n");
        text.push('\n');
        atomic_write(to, text.as_bytes(), false)?;
    }
    Ok(added)
}

/// Copies `from` over `to` when it's bigger; the old one goes to `bin`'s `_to_delete`.
fn take_bigger(from: &Path, to: &Path, bin: &Path) -> Result<bool> {
    if !from.is_file() || size(from) <= size(to) {
        return Ok(false);
    }
    if to.exists() {
        move_to_delete(bin, to)?;
    }
    fs::copy(from, to).with_context(|| tr!("io.copying", path = from.display()))?;
    Ok(true)
}

/// After a run: what the layer found goes into the library. Returns the pipelines added.
pub fn collect(root: &Root, inst: &Install) -> Result<usize> {
    let Some(src) = layer_dir(root, inst).filter(|d| d.is_dir()) else {
        return Ok(0);
    };
    let lib = library_dir(root);
    fs::create_dir_all(&lib)?;
    let mut added = 0;
    for f in LISTS {
        added += merge_list(&src.join(f), &lib.join(f))?;
    }
    for f in BLOBS {
        take_bigger(&src.join(f), &lib.join(f), &lib)?;
    }
    let sp = lib.join("sources.json");
    let mut s: Sources = read_json(&sp).unwrap_or_default();
    let e = s.layers.entry(inst.id.clone()).or_default();
    e.layer = inst.name.clone();
    e.time = now_iso();
    e.added += added;
    write_json(&sp, &s, false)?;
    Ok(added)
}

/// What the library holds.
pub fn library(root: &Root) -> Library {
    let lib = library_dir(root);
    let s: Sources = read_json(&lib.join("sources.json")).unwrap_or_default();
    let mut sources: Vec<Source> = s.layers.into_values().collect();
    sources.sort_by(|a, b| b.time.cmp(&a.time));
    Library {
        folder: lib.display().to_string(),
        pipelines: count(&lib),
        bytes: LISTS.iter().chain(BLOBS.iter()).map(|f| size(&lib.join(f))).sum(),
        sources,
    }
}

/// How many of the library's pipelines this layer doesn't know yet.
pub fn missing(root: &Root, inst: &Install) -> usize {
    let lib = library_dir(root);
    let Some(dir) = layer_dir(root, inst) else { return 0 };
    LISTS
        .iter()
        .map(|f| {
            let have: HashSet<String> = lines_of(&dir.join(f)).into_iter().collect();
            lines_of(&lib.join(f)).into_iter().filter(|l| !have.contains(l)).count()
        })
        .sum()
}

/// Copies the library into the layer's cache, so its next preload builds all of it. Returns the
/// pipelines added.
pub fn seed(root: &Root, inst: &Install) -> Result<usize> {
    let Some(dir) = layer_dir(root, inst) else {
        anyhow::bail!(tr!("pipelines.no_cache_folder", name = inst.name));
    };
    let lib = library_dir(root);
    fs::create_dir_all(&dir)?;
    let mut added = 0;
    for f in LISTS {
        added += merge_list(&lib.join(f), &dir.join(f))?;
    }
    let bin = dir.parent().unwrap_or(&dir).to_path_buf();
    for f in BLOBS {
        take_bigger(&lib.join(f), &dir.join(f), &bin)?;
    }
    let note = format!("{}\n{}\n", now_iso(), lib.display());
    atomic_write(&dir.join("seeded-from.txt"), note.as_bytes(), false)?;
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root_at(dir: &Path) -> Root {
        Root { exe_dir: dir.to_path_buf(), root: dir.to_path_buf(), portable: true }
    }

    #[test]
    fn found_pipelines_go_to_the_library_and_into_a_new_layer() {
        let t = tempfile::tempdir().unwrap();
        let root = root_at(t.path());
        let a = Install { id: "a".into(), name: "A".into(), cache_dir: t.path().join("ca").display().to_string(), ..Default::default() };
        let b = Install { id: "b".into(), name: "B".into(), cache_dir: t.path().join("cb").display().to_string(), ..Default::default() };
        let pa = layer_dir(&root, &a).unwrap();
        fs::create_dir_all(&pa).unwrap();
        fs::write(pa.join("drawn-pipelines.txt"), "one\ntwo\n").unwrap();
        fs::write(pa.join("created-pipelines.bin"), [1u8; 10]).unwrap();
        assert_eq!(collect(&root, &a).unwrap(), 2);
        assert_eq!(collect(&root, &a).unwrap(), 0);
        assert_eq!(library(&root).pipelines, 2);
        assert_eq!(missing(&root, &b), 2);
        let pb = layer_dir(&root, &b).unwrap();
        fs::create_dir_all(&pb).unwrap();
        fs::write(pb.join("drawn-pipelines.txt"), "two\nthree\n").unwrap();
        assert_eq!(seed(&root, &b).unwrap(), 1);
        assert_eq!(lines_of(&pb.join("drawn-pipelines.txt")), vec!["two", "three", "one"]);
        assert_eq!(size(&pb.join("created-pipelines.bin")), 10);
        assert!(pb.join("seeded-from.txt").is_file());
        assert_eq!(missing(&root, &b), 0);
    }
}
