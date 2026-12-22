//! Which layer type an exe belongs to, from the `detect` block of the layer types.
//!
//! The exe's name has to be one the type lists. When several types list it, or when something
//! speaks against the only one, the rest decides: the prefix most variable names inside the exe
//! have, how SOURCE-COMMIT.txt starts, files only one type has, and folder names. Nothing is run.
use crate::kinds::{Kind, Kinds};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

/// The type of one exe.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recognised {
    /// The type, or "" when none fits well enough: the person picks.
    pub kind: String,
    /// Types that fit too (the likely ones first), when the answer isn't certain.
    pub maybe: Vec<String>,
}

/// Variable names counted in an exe, by prefix; None for a file too small to be a layer.
type Counts = Option<BTreeMap<String, usize>>;
type Key = (PathBuf, u64, Option<SystemTime>, String);

/// A layer's exe is far larger; a smaller file says nothing for or against a type.
const SMALLEST_LAYER: u64 = 1 << 20;
/// Fewer names than this are chance, or a few variables borrowed from another layer.
const FEWEST_NAMES: usize = 10;

fn is_name_byte(b: u8) -> bool {
    b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_'
}

/// How many different `<PREFIX>_NAME` texts `bytes` holds, for each prefix.
pub fn count_names(bytes: &[u8], prefixes: &BTreeSet<String>) -> BTreeMap<String, usize> {
    let mut names: BTreeMap<&str, BTreeSet<&[u8]>> = BTreeMap::new();
    for (i, _) in bytes.iter().enumerate().filter(|(_, b)| **b == b'_') {
        for p in prefixes {
            if !bytes[..i].ends_with(p.as_bytes()) {
                continue;
            }
            let rest = &bytes[i + 1..bytes.len().min(i + 64)];
            let end = rest.iter().position(|b| !is_name_byte(*b)).unwrap_or(rest.len());
            if end >= 2 {
                names.entry(p).or_default().insert(&rest[..end]);
            }
        }
    }
    prefixes
        .iter()
        .map(|p| (p.clone(), names.get(p.as_str()).map_or(0, BTreeSet::len)))
        .collect()
}

/// `count_names` for a file, kept while the file stays the same.
fn names_in(exe: &Path, prefixes: &BTreeSet<String>) -> Counts {
    static MEMO: OnceLock<Mutex<HashMap<Key, BTreeMap<String, usize>>>> = OnceLock::new();
    let m = std::fs::metadata(exe).ok()?;
    if m.len() < SMALLEST_LAYER {
        return None;
    }
    let list = prefixes.iter().cloned().collect::<Vec<_>>().join(",");
    let key = (exe.to_path_buf(), m.len(), m.modified().ok(), list);
    let memo = MEMO.get_or_init(Default::default);
    if let Some(c) = memo.lock().unwrap().get(&key) {
        return Some(c.clone());
    }
    let c = count_names(&std::fs::read(exe).ok()?, prefixes);
    memo.lock().unwrap().insert(key, c.clone());
    Some(c)
}

/// The first line of the nearest SOURCE-COMMIT.txt at or above the exe, and its folder.
fn source_commit(exe: &Path) -> Option<(String, PathBuf)> {
    exe.ancestors().skip(1).take(5).find_map(|d| {
        let t = crate::util::read_text(&d.join("SOURCE-COMMIT.txt")).ok()?;
        Some((t.trim_start().to_lowercase(), d.to_path_buf()))
    })
}

/// What is known about one exe before any type is looked at.
struct Clues {
    exe_name: String,
    /// The prefix that leads; Some("") when the exe has too few names of any known one.
    lead: Option<String>,
    commit: Option<String>,
    /// Folders that belong to the layer: the exe's, the checkout's, the one with the commit file.
    dirs: Vec<PathBuf>,
}

/// How well a type fits: points, then the length of the folder name that matched (so
/// `larp-more-better` beats `larp` for a folder of that name).
type Score = (i32, usize);

fn score(k: &Kind, c: &Clues) -> Option<Score> {
    let d = &k.detect;
    if !d.exe_names.iter().any(|n| n.to_lowercase() == c.exe_name) {
        return None;
    }
    let mut points = 0;
    if let (false, Some(lead)) = (d.prefix_in_exe.is_empty(), &c.lead) {
        points += if d.prefix_in_exe.eq_ignore_ascii_case(lead) {
            4
        } else if k.prefixes.iter().any(|p| p.eq_ignore_ascii_case(lead)) {
            // A former name of this type, or another layer it took variables from.
            -1
        } else {
            -4
        };
    }
    if let (false, Some(commit)) = (d.source_commit.trim().is_empty(), &c.commit) {
        points += if commit.starts_with(&d.source_commit.trim().to_lowercase()) { 3 } else { -2 };
    }
    if d.markers.iter().any(|m| c.dirs.iter().any(|dir| dir.join(m).exists())) {
        points += 3;
    }
    let folder = d
        .folder_names
        .iter()
        .filter(|f| !f.is_empty())
        .map(|f| f.to_lowercase())
        .filter(|f| {
            c.dirs.iter().any(|dir| {
                dir.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().contains(f.as_str()))
            })
        })
        .map(|f| f.len())
        .max()
        .unwrap_or(0);
    if folder > 0 {
        points += 2;
    }
    Some((points, folder))
}

/// Every exe name (lower case) some type lists.
pub fn exe_names(kinds: &Kinds) -> BTreeSet<String> {
    kinds.kinds.values().flat_map(|k| &k.detect.exe_names).map(|n| n.to_lowercase()).collect()
}

/// The starts of folder names "Find layers next to the launcher" walks into (lower case).
pub fn folder_names(kinds: &Kinds) -> BTreeSet<String> {
    kinds
        .kinds
        .values()
        .flat_map(|k| &k.detect.folder_names)
        .map(|n| n.trim().to_lowercase())
        .filter(|n| !n.is_empty())
        .collect()
}

/// The type of `exe`, whose layer is in the folders `dirs`.
pub fn recognise(kinds: &Kinds, exe: &Path, dirs: &[&Path]) -> Recognised {
    let prefixes: BTreeSet<String> = kinds
        .kinds
        .values()
        .flat_map(|k| k.prefixes.iter().chain([&k.detect.prefix_in_exe]))
        .filter(|p| !p.is_empty())
        .map(|p| p.to_ascii_uppercase())
        .collect();
    let commit = source_commit(exe);
    let mut dirs: Vec<PathBuf> = dirs.iter().map(|d| d.to_path_buf()).collect();
    dirs.extend(commit.iter().map(|(_, d)| d.clone()));
    let clues = Clues {
        exe_name: exe.file_name().unwrap_or_default().to_string_lossy().to_lowercase(),
        lead: names_in(exe, &prefixes).map(|c| {
            c.into_iter()
                .filter(|(_, n)| *n >= FEWEST_NAMES)
                .max_by_key(|(_, n)| *n)
                .map(|(p, _)| p)
                .unwrap_or_default()
        }),
        commit: commit.map(|(t, _)| t),
        dirs,
    };
    let mut fits: Vec<(Score, usize, &String)> = kinds
        .kinds
        .iter()
        .filter_map(|(id, k)| {
            // Between equals the type that asks for the least comes first: it is the general one.
            let asks = k.detect.markers.len() + usize::from(!k.detect.source_commit.is_empty());
            Some((score(k, &clues)?, asks, id))
        })
        .collect();
    fits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(b.2)));
    let Some(((points, folder), _, best)) = fits.first() else {
        return Recognised::default();
    };
    if *points < 0 {
        return Recognised {
            kind: String::new(),
            maybe: fits.iter().map(|f| f.2.clone()).collect(),
        };
    }
    Recognised {
        kind: best.to_string(),
        maybe: fits[1..].iter().filter(|f| f.0 == (*points, *folder)).map(|f| f.2.clone()).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const SUSPECT: &str = r#"{ "format": 1, "id": "victory-suspect", "label": "Victory Suspect", "extends": "larp-family",
        "detect": { "exeNames": ["victory-suspect.exe", "bogdy.exe"], "prefixInExe": "SUSPECT",
                    "folderNames": ["victory-suspect"], "sourceCommit": "VIctory Suspect" },
        "prefixes": ["SUSPECT", "VICTORY", "BOGDY"] }"#;

    /// A file the size of a layer that names `n` variables of each prefix.
    pub fn exe_with(names: &[(&str, usize)]) -> Vec<u8> {
        let mut b = vec![0u8; SMALLEST_LAYER as usize];
        for (p, n) in names {
            for i in 0..*n {
                b.extend(format!("{p}_SETTING_{i}\0").bytes());
            }
        }
        b
    }

    fn put(dir: &Path, exe: &str, names: &[(&str, usize)]) -> PathBuf {
        fs::create_dir_all(dir).unwrap();
        let p = dir.join(exe);
        fs::write(&p, exe_with(names)).unwrap();
        p
    }

    #[test]
    fn one_exe_name_two_types() {
        let t = tempfile::tempdir().unwrap();
        let k = Kinds::built_in();
        let of = |dir: &Path| {
            let exe = put(dir, "larp.exe", &[("LARP", 200)]);
            recognise(&k, &exe, &[dir])
        };
        let sure = |id: &str| Recognised { kind: id.into(), maybe: vec![] };
        assert_eq!(of(&t.path().join("larp-v1.3.0")), sure("larp"));
        assert_eq!(of(&t.path().join("larp-more-better")), sure("larp-more-better"));
        // Named anything: the commit file or a file of its own tells.
        let d = t.path().join("a");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("SOURCE-COMMIT.txt"), "larp-more-better v0.8.1 (82a)").unwrap();
        assert_eq!(of(&d), sure("larp-more-better"));
        let d = t.path().join("b");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("ps5-pro.cmd"), "").unwrap();
        assert_eq!(of(&d), sure("larp-more-better"));
        // Nothing tells: the plain one, and the other is named.
        assert_eq!(of(&t.path().join("c")), Recognised { kind: "larp".into(), maybe: vec!["larp-more-better".into()] });
    }

    #[test]
    fn an_exe_that_speaks_against_its_only_type_is_not_guessed() {
        let t = tempfile::tempdir().unwrap();
        let k = crate::layertypes::build(&[("s.json".into(), SUSPECT.into())]);
        let suspect = put(&t.path().join("x"), "bogdy.exe", &[("SUSPECT", 545), ("VICTORY", 10)]);
        assert_eq!(recognise(&k, &suspect, &[]).kind, "victory-suspect");
        // Another layer's exe of the same name.
        let dir = t.path().join("victory-bogdy");
        let bogdy = put(&dir, "bogdy.exe", &[("BOGDY", 350), ("VICTORY", 11)]);
        let r = recognise(&k, &bogdy, &[&dir]);
        assert_eq!((r.kind.as_str(), r.maybe), ("", vec!["victory-suspect".to_string()]));
        // The same names in a folder of the type: an older version, from before the rename.
        let dir = t.path().join("victory-suspect-1.0");
        let old = put(&dir, "bogdy.exe", &[("BOGDY", 350)]);
        assert_eq!(recognise(&k, &old, &[&dir]).kind, "victory-suspect");
        // A fork with names of its own under a known exe name.
        let fork = put(&t.path().join("y"), "vodka.exe", &[("TEQUILA", 300)]);
        assert_eq!(recognise(&k, &fork, &[]).kind, "");
        assert_eq!(recognise(&k, &t.path().join("other.exe"), &[]), Recognised::default());
    }

    #[test]
    fn names_are_counted_once_each_and_by_whole_prefix() {
        let p: BTreeSet<String> = ["LARP", "VODKA"].map(String::from).into();
        let c = count_names(b"LARP_RT\0LARP_RT\0LARP_ONLARP_OFF\0LARP_x VODKA_", &p);
        assert_eq!(c["LARP"], 3);
        assert_eq!(c["VODKA"], 0);
    }
}
