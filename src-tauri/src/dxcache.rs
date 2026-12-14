//! NVIDIA's DirectX shader cache (`%LOCALAPPDATA%\NVIDIA\DXCache`): which of its files each
//! layer made, so that one layer's files can be cleared while another's are kept.
//!
//! The driver names a file `<app><rest>.nvph`, where the first four hex digits are the same for
//! every file of one program. The driver doesn't say which program that is, so Vice Deck notes it:
//! before a layer starts, the folder's files are listed, and after it ends, the prefixes of the
//! files that are new or changed are put down against that layer in `dxcache.json`.
//! Clearing moves the files of the chosen prefixes to `%LOCALAPPDATA%\NVIDIA\_to_delete\`
//! (the same drive, so nothing is copied); nothing is deleted.
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// The digits that name one program's files.
const PREFIX: usize = 4;

/// File name -> (size, modified seconds).
pub type Snap = BTreeMap<String, (u64, u64)>;

/// What Vice Deck has seen of one prefix.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Seen {
    /// Layer kinds whose runs wrote these files (vodka, larp, darner...).
    pub kinds: BTreeSet<String>,
    /// The installs' names, as they were then.
    pub installs: BTreeSet<String>,
    pub last: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Book {
    pub prefixes: BTreeMap<String, Seen>,
}

/// One prefix as the Tools panel shows it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub prefix: String,
    pub files: usize,
    pub bytes: u64,
    /// Newest file's time (seconds since 1970).
    pub newest: u64,
    pub kinds: Vec<String>,
    pub installs: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub dir: String,
    pub exists: bool,
    pub groups: Vec<Group>,
}

/// `%LOCALAPPDATA%\NVIDIA\DXCache`.
pub fn dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(|l| PathBuf::from(l).join("NVIDIA").join("DXCache"))
}

fn prefix(name: &str) -> Option<String> {
    let p: String = name.chars().take(PREFIX).collect();
    (p.len() == PREFIX && p.chars().all(|c| c.is_ascii_hexdigit())).then(|| p.to_lowercase())
}

/// The folder's files now (empty when it isn't there).
pub fn snapshot(dir: &Path) -> Snap {
    let mut out = Snap::new();
    let Ok(rd) = fs::read_dir(dir) else {
        return out;
    };
    for e in rd.flatten() {
        let Ok(m) = e.metadata() else { continue };
        if !m.is_file() {
            continue;
        }
        let t = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        out.insert(e.file_name().to_string_lossy().into_owned(), (m.len(), t));
    }
    out
}

/// The prefixes of files that are new or changed since `before`.
pub fn touched(before: &Snap, after: &Snap) -> BTreeSet<String> {
    after
        .iter()
        .filter(|(n, v)| before.get(*n) != Some(v))
        .filter_map(|(n, _)| prefix(n))
        .collect()
}

fn book_path(root: &Path) -> PathBuf {
    root.join("dxcache.json")
}

pub fn load(root: &Path) -> Book {
    crate::util::read_json(&book_path(root)).unwrap_or_default()
}

/// Puts down the prefixes a run of `kind` / `install` wrote. Returns them.
pub fn record(
    root: &Path,
    before: &Snap,
    after: &Snap,
    kind: &str,
    install: &str,
) -> Result<BTreeSet<String>> {
    let new = touched(before, after);
    if new.is_empty() {
        return Ok(new);
    }
    let mut book = load(root);
    for p in &new {
        let s = book.prefixes.entry(p.clone()).or_default();
        s.kinds.insert(kind.to_string());
        s.installs.insert(install.to_string());
        s.last = crate::util::now_iso();
    }
    crate::util::write_json(&book_path(root), &book, false)?;
    Ok(new)
}

/// Every prefix in the folder now, with what is known of it.
pub fn view(root: &Path, dir: &Path) -> View {
    let book = load(root);
    let mut groups: BTreeMap<String, Group> = BTreeMap::new();
    for (name, (len, t)) in snapshot(dir) {
        let Some(p) = prefix(&name) else { continue };
        let g = groups.entry(p.clone()).or_insert_with(|| {
            let seen = book.prefixes.get(&p).cloned().unwrap_or_default();
            Group {
                prefix: p.clone(),
                files: 0,
                bytes: 0,
                newest: 0,
                kinds: seen.kinds.into_iter().collect(),
                installs: seen.installs.into_iter().collect(),
            }
        });
        g.files += 1;
        g.bytes += len;
        g.newest = g.newest.max(t);
    }
    let mut groups: Vec<Group> = groups.into_values().collect();
    groups.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    View {
        dir: dir.display().to_string(),
        exists: dir.is_dir(),
        groups,
    }
}

/// Moves every file of `prefixes` to `<dir>\..\_to_delete\DXCache-<stamp>\`. Returns that folder
/// and how many files moved. The caller makes sure no game runs.
pub fn clear(dir: &Path, prefixes: &[String]) -> Result<(PathBuf, usize)> {
    let want: BTreeSet<String> = prefixes.iter().map(|p| p.to_lowercase()).collect();
    if want.is_empty() {
        bail!(tr!("dxcache.nothing_chosen"));
    }
    let base = dir.parent().unwrap_or(dir).join("_to_delete");
    let mut dest = base.join(format!("DXCache-{}", crate::util::now_stamp()));
    let mut n = 2;
    while dest.exists() {
        dest = base.join(format!("DXCache-{}-{n}", crate::util::now_stamp()));
        n += 1;
    }
    let mut moved = 0;
    for name in snapshot(dir).keys() {
        if prefix(name).is_some_and(|p| want.contains(&p)) {
            fs::create_dir_all(&dest)?;
            let from = dir.join(name);
            fs::rename(&from, dest.join(name))
                .with_context(|| tr!("util.moving_to", a0 = from.display(), a1 = dest.display()))?;
            moved += 1;
        }
    }
    Ok((dest, moved))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(d: &Path, name: &str, bytes: &[u8]) {
        fs::write(d.join(name), bytes).unwrap();
    }

    #[test]
    fn a_runs_new_files_are_put_down_and_only_the_chosen_layers_are_moved() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("vd");
        let dx = t.path().join("NVIDIA").join("DXCache");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&dx).unwrap();
        file(&dx, "408da91c0001.nvph", b"vodka");
        file(&dx, "23e0a91c0001.nvph", b"other program");
        let before = snapshot(&dx);
        // A Darner run writes files of its own prefix and touches nothing else.
        file(&dx, "0002a91c0001.nvph", b"darner");
        file(&dx, "0002a91c0002.nvph", b"darner too");
        let after = snapshot(&dx);
        let got = record(&root, &before, &after, "darner", "Darner main").unwrap();
        assert_eq!(got.into_iter().collect::<Vec<_>>(), ["0002"]);
        // A VODKA run grows its own file.
        let before = snapshot(&dx);
        file(&dx, "408da91c0001.nvph", b"vodka, more of it");
        let after = snapshot(&dx);
        record(&root, &before, &after, "vodka", "VODKA v0.7.0").unwrap();

        let v = view(&root, &dx);
        let by = |p: &str| v.groups.iter().find(|g| g.prefix == p).unwrap().clone();
        assert_eq!(by("0002").kinds, ["darner"]);
        assert_eq!(by("0002").files, 2);
        assert_eq!(by("408d").installs, ["VODKA v0.7.0"]);
        assert!(by("23e0").kinds.is_empty(), "never seen written by a layer");

        let (dest, n) = clear(&dx, &["0002".into()]).unwrap();
        assert_eq!(n, 2);
        assert!(dest.join("0002a91c0002.nvph").is_file());
        assert!(dx.join("408da91c0001.nvph").is_file(), "VODKA's kept");
        assert!(dx.join("23e0a91c0001.nvph").is_file());
        assert!(dest.starts_with(t.path().join("NVIDIA").join("_to_delete")));
    }

    #[test]
    fn names_without_a_hex_start_are_left_alone() {
        assert_eq!(prefix("408da91c.nvph").as_deref(), Some("408d"));
        assert_eq!(prefix("Readme.txt"), None);
        assert_eq!(prefix("ab"), None);
    }
}
