//! Keeping larp's own save folder (`%LOCALAPPDATA%\larp\data\<title>\saves`) in step with a
//! player, for a player with the switch on.
//!
//! - After each session (and when the switch is turned on) the player's saves are copied there.
//!   What was there is moved, never deleted, to `%LOCALAPPDATA%\larp\_to_delete\saves-<time>`.
//! - Before a Play, saves made in that folder since the launcher last copied to it (larp started
//!   on its own) are archived into the player's library, so nothing played outside is lost.
//!
//! Nothing here runs for a player with the switch off: the folder is otherwise only read.

use anyhow::Result;
use std::fs;
use std::path::{Path, PathBuf};

use crate::model::PlayerPaths;

const RECORD: &str = "larp-folder.txt";

/// larp's own save folder on this PC.
pub fn folder() -> Option<PathBuf> {
    let l = std::env::var("LOCALAPPDATA").ok()?;
    Some(
        Path::new(&l)
            .join("larp")
            .join("data")
            .join(crate::store::TITLE_ID)
            .join("saves"),
    )
}

/// A fingerprint of every file under `dir` (relative name and contents); 0 for none.
pub fn fingerprint(dir: &Path) -> u64 {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(base, &p, out);
            } else {
                let rel = p.strip_prefix(base).unwrap_or(&p).display().to_string();
                out.push((rel.to_lowercase(), p));
            }
        }
    }
    let mut files = vec![];
    walk(dir, dir, &mut files);
    if files.is_empty() {
        return 0;
    }
    files.sort();
    let mut h: u64 = 0xcbf29ce484222325;
    let mut eat = |b: &[u8]| {
        for x in b {
            h ^= *x as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    };
    for (rel, p) in files {
        eat(rel.as_bytes());
        eat(&[0]);
        eat(&fs::read(&p).unwrap_or_default());
        eat(&[1]);
    }
    h
}

fn recorded(pp: &PlayerPaths) -> Option<u64> {
    fs::read_to_string(pp.dir.join(RECORD))
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// Archive saves made in `larp` since the launcher last copied to it. Returns how many were new
/// to the library.
pub fn pull(pp: &PlayerPaths, larp: &Path) -> Result<usize> {
    let now = fingerprint(larp);
    if now == 0 || Some(now) == recorded(pp) || now == fingerprint(&pp.saves()) {
        return Ok(0);
    }
    Ok(crate::saves::archive(larp, &pp.library(), Some(tr!("larpdir.larp_s_own_folder")))?.len())
}

/// Copy the player's saves into `larp`, moving what was there to `<larp's root>\_to_delete`.
pub fn push(pp: &PlayerPaths, larp: &Path, bin_root: &Path) -> Result<String> {
    let src = pp.saves();
    let want = fingerprint(&src);
    if want == 0 {
        return Ok(tr!("larpdir.the_player_has_no_saves_yet").to_string());
    }
    if fingerprint(larp) == want {
        fs::write(pp.dir.join(RECORD), want.to_string())?;
        return Ok(tr!("larpdir.already_matches", a0 = larp.display()));
    }
    let mut note = String::new();
    if larp.exists() {
        let moved = crate::util::move_to_delete(bin_root, larp)?;
        note = tr!("larpdir.what_was_there_is_in", a0 = moved.display());
    }
    let n = crate::util::copy_tree(&src, larp)?;
    fs::write(pp.dir.join(RECORD), fingerprint(larp).to_string())?;
    Ok(tr!(
        "larpdir.files_copied_to",
        n = n,
        a0 = larp.display(),
        note = note
    ))
}

/// The usual places: larp's folder on this PC and its `_to_delete` beside `larp\data`.
pub fn push_here(pp: &PlayerPaths) -> Result<String> {
    let larp = folder().ok_or_else(|| anyhow::anyhow!(tr!("larpdir.localappdata_is_not_set")))?;
    let bin_root = larp.ancestors().nth(3).unwrap_or(&larp).to_path_buf();
    push(pp, &larp, &bin_root)
}

pub fn pull_here(pp: &PlayerPaths) -> Result<usize> {
    match folder() {
        Some(f) => pull(pp, &f),
        None => Ok(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_parks_the_old_folder_and_pull_only_takes_outside_changes() {
        let t = tempfile::tempdir().unwrap();
        let pp = PlayerPaths {
            dir: t.path().join("p"),
        };
        let larp = t.path().join("larp").join("data").join("T").join("saves");
        fs::create_dir_all(pp.saves().join("c")).unwrap();
        fs::write(pp.saves().join("c").join("1"), b"mine").unwrap();
        fs::create_dir_all(&larp).unwrap();
        fs::write(larp.join("old"), b"old").unwrap();
        let r = push(&pp, &larp, &t.path().join("larp")).unwrap();
        assert!(r.contains("1 files copied"), "{r}");
        assert_eq!(fs::read(larp.join("c").join("1")).unwrap(), b"mine");
        assert!(!larp.join("old").exists());
        let bin: Vec<_> = fs::read_dir(t.path().join("larp").join("_to_delete"))
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(bin.len(), 1);
        assert!(bin[0].path().join("old").is_file());
        // Unchanged since the copy: nothing to pull, and a second push changes nothing.
        assert_eq!(pull(&pp, &larp).unwrap(), 0);
        assert!(
            push(&pp, &larp, &t.path().join("larp"))
                .unwrap()
                .contains("already matches")
        );
        // Played outside: the folder differs from the record, so pull looks at it.
        fs::write(larp.join("c").join("1"), b"played").unwrap();
        assert_ne!(Some(fingerprint(&larp)), recorded(&pp));
        let _ = pull(&pp, &larp).unwrap();
    }
}
