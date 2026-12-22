//! A layer's own data folder: the untouched `settings.ini` the layer writes on a first start
//! (the source of its settings list), and the other ini files it writes there, whose values a
//! layer and a settings profile can set for every run.
use crate::model::Profile;
use crate::store::{Install, Root, TITLE_ID};
use crate::util::{atomic_write, read_text};
use anyhow::Result;
use serde::Serialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// The layer's own `settings.ini` (written by the layer into its own data folder).
pub fn reference_ini(root: &Root, inst: &Install) -> PathBuf {
    root.layer_data(inst).join(TITLE_ID).join("settings.ini")
}

/// For a layer that comes with its list of settings as a file (`settingsList.how: file`): keeps
/// the reference `settings.ini` the same as that file, so no start is needed to get the list.
/// Nothing happens when the file isn't there (a build that hasn't been packed).
pub fn take_list(root: &Root, inst: &Install, kind: &crate::kinds::Kind) {
    let Some(list) = kind.settings_list.as_ref().filter(|s| s.how == "file") else { return };
    let exe = root.resolve(&inst.exe);
    let rel = list.path.strip_prefix("{exeDir}").unwrap_or(&list.path).trim_start_matches(['\\', '/']);
    if rel.is_empty() {
        return;
    }
    let from = exe.parent().unwrap_or(Path::new(".")).join(rel);
    let to = reference_ini(root, inst);
    let Ok(text) = fs::read(&from) else { return };
    let same = fs::read(&to).is_ok_and(|t| t == text);
    if same && crate::settings::schema_path(root, &inst.id).is_file() {
        return;
    }
    let taken = (|| -> Result<()> {
        if !same {
            fs::create_dir_all(to.parent().unwrap_or(Path::new(".")))?;
            atomic_write(&to, &text, false)?;
        }
        crate::settings::set_source(root, inst, &to)?;
        Ok(())
    })();
    if let Err(x) = taken {
        crate::log(root, &format!("settings list {}: {x:#}", from.display()));
    }
}

/// Files Vice Deck or the game manage some other way, never listed as "other ini files".
fn skipped(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n == "settings.ini" || n == "settings.launcher.ini" || n == "bindings.ini" || n.ends_with(".bak")
}

/// One of the other ini files a layer wrote into its data folder.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IniFile {
    /// Its path inside the data folder, with `\` (`7952987A\menu_style.ini`).
    pub path: String,
    /// Its keys in order with the layer's own values.
    pub keys: Vec<(String, String)>,
    /// The comment lines just above each key (what the layer says about it).
    pub about: BTreeMap<String, String>,
}

fn rel(base: &Path, p: &Path) -> String {
    p.strip_prefix(base)
        .map(|r| r.display().to_string())
        .unwrap_or_else(|_| p.display().to_string())
}

/// The ini files in the layer's data folder (two levels down), but settings.ini, bindings.ini
/// and the save, storage and temp folders.
pub fn other_inis(root: &Root, inst: &Install) -> Vec<IniFile> {
    let base = root.layer_data(inst);
    let mut out = vec![];
    let mut dirs = vec![(base.clone(), 0)];
    while let Some((d, depth)) = dirs.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if p.is_dir() {
                let low = name.to_ascii_lowercase();
                if depth < 2 && !matches!(low.as_str(), "saves" | "storage" | "temp" | "logs") {
                    dirs.push((p, depth + 1));
                }
            } else if name.to_ascii_lowercase().ends_with(".ini") && !skipped(&name) {
                let text = read_text(&p).unwrap_or_default();
                let (keys, about) = keys_of(&text);
                out.push(IniFile {
                    path: rel(&base, &p),
                    keys,
                    about,
                });
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

fn split_kv(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    if t.is_empty() || t.starts_with(';') || t.starts_with('#') || t.starts_with('[') {
        return None;
    }
    let (k, v) = t.split_once('=')?;
    let k = k.trim();
    (!k.is_empty()).then(|| (k.to_string(), v.trim().to_string()))
}

fn keys_of(text: &str) -> (Vec<(String, String)>, BTreeMap<String, String>) {
    let (mut keys, mut about) = (vec![], BTreeMap::new());
    let mut comment: Vec<String> = vec![];
    for raw in text.lines() {
        let t = raw.trim();
        if let Some(c) = t.strip_prefix(';').or_else(|| t.strip_prefix('#')) {
            comment.push(c.trim().to_string());
        } else if let Some((k, v)) = split_kv(t) {
            if !comment.is_empty() {
                about.insert(k.clone(), comment.join(" "));
            }
            comment.clear();
            if !keys.iter().any(|(x, _)| x == &k) {
                keys.push((k, v));
            }
        } else {
            comment.clear();
        }
    }
    (keys, about)
}

/// `text` with each `key = value` line of `values` changed (the first of each key), and the
/// keys it lacks added at the end. Everything else stays as it was.
pub fn patch(text: &str, values: &BTreeMap<String, String>) -> String {
    let mut done: Vec<&str> = vec![];
    let mut out = String::new();
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    for raw in text.lines() {
        if let Some((k, _)) = split_kv(raw) {
            if let Some((key, v)) = values.get_key_value(&k) {
                if !done.contains(&key.as_str()) {
                    done.push(key.as_str());
                    out.push_str(&format!("{k} = {v}{nl}"));
                    continue;
                }
            }
        }
        out.push_str(raw);
        out.push_str(nl);
    }
    for (k, v) in values {
        if !done.contains(&k.as_str()) {
            out.push_str(&format!("{k} = {v}{nl}"));
        }
    }
    out
}

/// The values a run sets in each other ini file: the layer's, then the profile's over them.
pub fn merged(inst: &Install, profile: Option<&Profile>) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut m: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for src in [Some(&inst.ini_values), profile.map(|p| &p.ini_values)]
        .into_iter()
        .flatten()
    {
        for (file, vals) in src {
            let e = m.entry(file.clone()).or_default();
            for (k, v) in vals {
                if !v.trim().is_empty() {
                    e.insert(k.clone(), v.trim().to_string());
                }
            }
        }
    }
    m.retain(|_, v| !v.is_empty());
    m
}

/// Before a run: each other ini file with values set gets them in the run's data folder (the
/// player's copy, else the layer's own file as the start, else a new file). Files with no
/// values are left to the layer. Returns the files written.
pub fn write_before_launch(
    root: &Root,
    inst: &Install,
    profile: Option<&Profile>,
    data_dir: &Path,
) -> Result<Vec<String>> {
    let mut written = vec![];
    let own = root.layer_data(inst);
    for (file, vals) in merged(inst, profile) {
        // Only paths inside the data folder.
        if file.contains("..") || Path::new(&file).is_absolute() {
            continue;
        }
        let target = data_dir.join(&file);
        let base = if target.is_file() {
            read_text(&target).unwrap_or_default()
        } else {
            read_text(&own.join(&file)).unwrap_or_default()
        };
        let text = patch(&base, &vals);
        if text != base || !target.is_file() {
            if let Some(d) = target.parent() {
                fs::create_dir_all(d)?;
            }
            atomic_write(&target, text.as_bytes(), false)?;
            written.push(file);
        }
    }
    Ok(written)
}

/// An `env.ini` beside the layer's exe or in a folder above (larp-more-better reads one, and its
/// values win over the launch variables): its path, if there is one.
pub fn env_ini(root: &Root, inst: &Install) -> Option<PathBuf> {
    let exe = root.resolve(&inst.exe);
    exe.ancestors()
        .skip(1)
        .take(3)
        .map(|d| d.join("env.ini"))
        .find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patch_changes_only_the_keys_given() {
        let t = "; style\r\n[menu]\r\nstyle = new\r\nkept = 1\r\n";
        let mut v = BTreeMap::new();
        v.insert("style".to_string(), "classic".to_string());
        v.insert("added".to_string(), "2".to_string());
        let out = patch(t, &v);
        assert_eq!(out, "; style\r\n[menu]\r\nstyle = classic\r\nkept = 1\r\nadded = 2\r\n");
    }

    #[test]
    fn a_settings_list_that_comes_with_the_layer_is_taken_and_kept_up_to_date() {
        let t = tempfile::tempdir().unwrap();
        let root = Root { exe_dir: t.path().into(), root: t.path().into(), portable: true };
        let inst = Install { id: "s".into(), exe: "s\\victory-suspect.exe".into(), ..Default::default() };
        let kinds = crate::kinds::Kinds::built_in();
        let own = t.path().join("s");
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join("victory-suspect.exe"), "x").unwrap();
        take_list(&root, &inst, &kinds.kinds["victory-suspect"]);
        assert!(!reference_ini(&root, &inst).exists(), "a build without the file");
        for (text, n) in [("; Values: off, on.\nvignette = default\n", 1), ("vignette = default\nhdr = default\n", 2)] {
            fs::write(own.join("default-settings.ini"), text).unwrap();
            take_list(&root, &inst, &kinds.kinds["victory-suspect"]);
            assert_eq!(fs::read_to_string(reference_ini(&root, &inst)).unwrap(), text);
            assert_eq!(crate::settings::load(&root, &inst).unwrap().keys.len(), n);
        }
        let other = Install { id: "v".into(), ..inst.clone() };
        take_list(&root, &other, &kinds.kinds["vodka"]);
        assert!(!reference_ini(&root, &other).exists());
    }

    #[test]
    fn other_inis_and_writing_them() {
        let t = tempfile::tempdir().unwrap();
        let root = Root {
            exe_dir: t.path().into(),
            root: t.path().into(),
            portable: true,
        };
        let inst = Install {
            id: "lmb".into(),
            ..Default::default()
        };
        let own = root.layer_data(&inst).join(TITLE_ID);
        fs::create_dir_all(own.join("saves")).unwrap();
        fs::write(own.join("settings.ini"), "a = 1\n").unwrap();
        fs::write(own.join("menu_style.ini"), "; the menu look\nstyle = new\nother = x\n").unwrap();
        fs::write(own.join("saves").join("x.ini"), "q = 1\n").unwrap();
        let list = other_inis(&root, &inst);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].path, format!("{TITLE_ID}\\menu_style.ini"));
        assert_eq!(list[0].keys[0], ("style".into(), "new".into()));
        assert_eq!(list[0].about["style"], "the menu look");

        let mut inst = inst;
        let file = list[0].path.clone();
        inst.ini_values.entry(file.clone()).or_default().insert("style".into(), "classic".into());
        let prof = Profile {
            ini_values: [(file.clone(), [("other".to_string(), "y".to_string())].into())].into(),
            ..Default::default()
        };
        let player = t.path().join("player");
        let w = write_before_launch(&root, &inst, Some(&prof), &player).unwrap();
        assert_eq!(w, vec![file.clone()]);
        let text = fs::read_to_string(player.join(&file)).unwrap();
        assert!(text.contains("style = classic") && text.contains("other = y") && text.contains("; the menu look"));
        // The layer's own file is never changed.
        assert!(fs::read_to_string(own.join("menu_style.ini")).unwrap().contains("style = new"));
    }
}
