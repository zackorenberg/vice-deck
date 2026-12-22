//! The `layer-types\` folder: layer types a person adds or changes, one JSON file each. Read at
//! the start and on Reload, joined and checked in `layertypes.rs`. A file that is new or changed
//! since the person last said OK is shown on the Layers page with the commands it can run.
use crate::kinds::{Kind, Kinds};
use crate::layertypes::Problem;
use crate::store::Root;
use crate::{AppState, R, S, e, log};
use anyhow::Result;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::State;

const README: &str = include_str!("../defaults/layer-types-readme.txt");
/// A layer type is a page or two of text; anything this large is another kind of file.
const LARGEST: u64 = 1 << 20;

pub fn dir_in(root: &Path) -> PathBuf {
    root.join("layer-types")
}

pub fn dir(root: &Root) -> PathBuf {
    dir_in(&root.root)
}

/// File name → SHA-256 of the text the person has seen.
fn seen_path(root: &Root) -> PathBuf {
    root.root.join("layer-types-seen.json")
}

fn seen(root: &Root) -> BTreeMap<String, String> {
    crate::util::read_text(&seen_path(root))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Makes the folder and its README, once: a README someone removed or changed stays that way.
fn make_folder(root: &Root) -> Result<()> {
    let d = dir(root);
    if !d.is_dir() {
        std::fs::create_dir_all(&d)?;
        std::fs::write(d.join("README.txt"), README.replace("\r\n", "\n").replace('\n', "\r\n"))?;
    }
    Ok(())
}

/// The built-in types with the folder's files laid over them, in name order.
pub fn load(root: &Root) -> Kinds {
    if let Err(x) = make_folder(root) {
        log(root, &format!("layer-types folder: {x:#}"));
    }
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir(root))
        .into_iter()
        .flatten()
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")))
        .collect();
    paths.sort_by_key(|p| p.to_string_lossy().to_lowercase());
    let mut added = vec![];
    let mut unread = vec![];
    for p in paths {
        let file = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let large = std::fs::metadata(&p).is_ok_and(|m| m.len() > LARGEST);
        let text = if large {
            Err(tr!("typefiles.too_large").to_string())
        } else {
            crate::util::read_text(&p).map_err(|x| format!("{x:#}"))
        };
        match text {
            Ok(t) => added.push((file, t)),
            Err(text) => unread.push(Problem { file, error: true, text }),
        }
    }
    let mut kinds = crate::layertypes::build(&added);
    kinds.problems.extend(unread);
    for p in &kinds.problems {
        log(root, &format!("layer-types\\{}: {}", p.file, p.text));
    }
    kinds
}

/// One command of an added or changed type, as the Layers page shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandView {
    pub what: String,
    pub line: String,
    /// It runs with administrator rights.
    pub admin: bool,
}

/// One file of the folder.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub file: String,
    /// The type it is about; empty when the file couldn't be used.
    pub id: String,
    pub label: String,
    /// It changes a type that ships with Vice Deck.
    pub changes_built_in: bool,
    /// `new`, `changed` (since the person last said OK), `ok` or `broken`.
    pub state: String,
    /// Why it couldn't be used, or what in it nothing reads.
    pub notes: Vec<String>,
    pub commands: Vec<CommandView>,
}

/// Everything the type can start: always the layer's own exe.
fn commands(k: &Kind) -> Vec<CommandView> {
    let exe = k.detect.exe_names.first().map_or("", String::as_str);
    let mut v: Vec<CommandView> = vec![];
    let mut add = |what: &str, args: &[String], admin: bool| {
        if !args.is_empty() {
            let line = [&[exe.to_string()], args].concat().join(" ");
            v.push(CommandView { what: what.into(), line, admin });
        }
    };
    add(tr!("typefiles.play"), &k.play, false);
    if let Some(p) = &k.preload {
        add(tr!("typefiles.preload"), &p.args, false);
        for more in p.variants.values() {
            add(tr!("typefiles.preload"), &[p.args.as_slice(), more.as_slice()].concat(), false);
        }
    }
    for c in k.prepare_commands.values() {
        add(tr!("typefiles.preload"), &c.args, false);
    }
    add(tr!("typefiles.translate"), k.translate.as_deref().unwrap_or_default(), false);
    if let Some(s) = &k.settings_list {
        add(tr!("typefiles.settings_list"), &s.args, false);
    }
    if let Some(c) = &k.nv_profile_check {
        add(tr!("typefiles.nv_profile_check"), &c.args, false);
    }
    add(tr!("typefiles.nv_profile"), k.nv_profile.as_deref().unwrap_or_default(), true);
    v
}

/// The folder's files as last read, for the Layers page.
pub fn view(root: &Root, kinds: &Kinds) -> Vec<View> {
    let seen = seen(root);
    let notes = |file: &str| -> Vec<String> {
        kinds.problems.iter().filter(|p| p.file == file).map(|p| p.text.clone()).collect()
    };
    let mut v: Vec<View> = kinds
        .files
        .iter()
        .map(|f| {
            let kind = kinds.kinds.get(&f.id);
            View {
                file: f.file.clone(),
                id: f.id.clone(),
                label: kind.map(|k| k.label.clone()).unwrap_or_default(),
                changes_built_in: f.changes_built_in,
                state: match seen.get(&f.file) {
                    Some(s) if *s == f.sha => "ok",
                    Some(_) => "changed",
                    None => "new",
                }
                .into(),
                notes: notes(&f.file),
                commands: kind.map(commands).unwrap_or_default(),
            }
        })
        .collect();
    for p in kinds.problems.iter().filter(|p| p.error) {
        v.push(View {
            file: p.file.clone(),
            id: String::new(),
            label: String::new(),
            changes_built_in: false,
            state: "broken".into(),
            notes: notes(&p.file),
            commands: vec![],
        });
    }
    v.sort_by_key(|f| f.file.to_lowercase());
    v
}

/// Keeps which files the person has seen, as they are now.
pub fn mark_seen(root: &Root, kinds: &Kinds) -> Result<()> {
    let now: BTreeMap<&str, &str> = kinds.files.iter().map(|f| (f.file.as_str(), f.sha.as_str())).collect();
    crate::util::atomic_write(&seen_path(root), &serde_json::to_vec_pretty(&now)?, false)
}

/// Reads the folder again. Not while a layer runs: its type has to stay the one it started with.
#[tauri::command]
pub async fn reload_layer_types(st: State<'_, Arc<AppState>>) -> R<()> {
    if st.run.lock().unwrap().is_some() || st.job.lock().unwrap().as_ref().is_some_and(|j| j.ok.is_none()) {
        return Err(tr!("typefiles.not_while_running").to_string());
    }
    let kinds = load(&st.root);
    log(&st.root, &format!("layer types read again: {} files used", kinds.files.len()));
    *st.kinds.lock().unwrap() = kinds;
    Ok(())
}

/// The person has read the notices about new and changed files.
#[tauri::command]
pub fn seen_layer_types(st: S) -> R<()> {
    e(mark_seen(&st.root, &st.kinds.lock().unwrap()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const NEW: &str = r#"{ "format": 1, "id": "tequila", "label": "Tequila", "extends": "larp-family",
        "detect": { "exeNames": ["tequila.exe"], "prefixInExe": "TEQUILA", "folderNames": ["tequila"] },
        "prefixes": ["TEQUILA"] }"#;

    fn root(t: &tempfile::TempDir) -> Root {
        fs::create_dir_all(t.path().join("logs")).unwrap();
        Root { exe_dir: t.path().into(), root: t.path().into(), portable: true }
    }

    #[test]
    fn a_dropped_file_is_a_type_and_is_announced_until_seen() {
        let t = tempfile::tempdir().unwrap();
        let r = root(&t);
        assert_eq!(load(&r).kinds.len(), Kinds::built_in().kinds.len());
        assert!(dir(&r).join("README.txt").is_file());
        fs::write(dir(&r).join("tequila.json"), NEW).unwrap();
        fs::write(dir(&r).join("notes.txt"), "not a type").unwrap();
        let k = load(&r);
        assert_eq!(k.problems, []);
        // Nothing else is needed for its layers to be found.
        let layer = t.path().join("tequila-1.0");
        fs::create_dir_all(&layer).unwrap();
        fs::write(layer.join("tequila.exe"), "").unwrap();
        assert_eq!(crate::detect::candidate_dirs(&k, t.path(), false), [layer.clone()]);
        assert_eq!(crate::detect::detect(&k, &layer)[0].install.kind, "tequila");

        let v = view(&r, &k);
        assert_eq!((v.len(), v[0].state.as_str(), v[0].changes_built_in), (1, "new", false));
        assert_eq!(v[0].commands[0].line, "tequila.exe run {gameExe} --execute {consoleArgs}");
        let admin: Vec<bool> = v[0].commands.iter().map(|c| c.admin).collect();
        assert_eq!(admin, [false, true], "the NVIDIA profile runs as administrator");
        mark_seen(&r, &k).unwrap();
        assert_eq!(view(&r, &load(&r))[0].state, "ok");
        fs::write(dir(&r).join("tequila.json"), NEW.replace("Tequila", "Tequila 2")).unwrap();
        assert_eq!(view(&r, &load(&r))[0].state, "changed");
    }

    #[test]
    fn a_broken_file_says_why_and_the_rest_works() {
        let t = tempfile::tempdir().unwrap();
        let r = root(&t);
        load(&r);
        fs::write(dir(&r).join("a.json"), "{").unwrap();
        fs::write(dir(&r).join("vodka.json"), r#"{ "format": 1, "id": "vodka", "label": "Mine", "typo": 1 }"#).unwrap();
        let k = load(&r);
        let v = view(&r, &k);
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].file.as_str(), v[0].state.as_str(), v[0].notes.len()), ("a.json", "broken", 1));
        assert!(v[1].changes_built_in && v[1].notes[0].contains("typo"));
        assert_eq!(k.kinds["vodka"].label, "Mine");
        // A README someone took away stays away.
        fs::remove_file(dir(&r).join("README.txt")).unwrap();
        load(&r);
        assert!(!dir(&r).join("README.txt").exists());
    }
}
