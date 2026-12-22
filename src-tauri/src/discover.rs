//! What a layer can be told at launch, found from the layer itself instead of a fixed list:
//!
//! 1. its own documentation (`docs\*.md` beside or above the exe): table rows
//!    `| \`LARP_X\` | values | default | what it does |` give a name, values and a description;
//! 2. the names inside the exe (`LARP_...` text), for the ones the documentation leaves out;
//! 3. its help (`<exe> --help`, `<exe> <verb> --help` for the verbs it is started with) for
//!    the command-line arguments.
//!
//! What it finds is kept per exe (by its SHA-256) in `schemas\options-<sha>.json`, so it is
//! looked for once per layer build.
use crate::kinds::Kind;
use crate::store::{Install, Root};
use anyhow::Result;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct FoundVar {
    pub name: String,
    /// The values the documentation lists (`on`, `off`...), or what it says they are.
    pub values: String,
    pub default: String,
    pub about: String,
    /// `docs` or `exe`.
    pub source: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct FoundFlag {
    /// `--stream-budget`.
    pub flag: String,
    /// `<MB>`, when it takes a value.
    pub value: String,
    pub about: String,
    /// The command it belongs to (`run`, `prepare-shaders`), "" for the exe's own.
    pub verb: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Found {
    pub vars: Vec<FoundVar>,
    pub flags: Vec<FoundFlag>,
    /// Where they were read from (files and commands), for the screen's note.
    pub sources: Vec<String>,
}

fn cache_path(root: &Root, sha: &str) -> PathBuf {
    root.root.join("schemas").join(format!("options-{sha}.json"))
}

/// What was found before for this exe, without looking again.
pub fn cached(root: &Root, inst: &Install) -> Option<Found> {
    let sha = crate::util::sha256_file(&root.resolve(&inst.exe)).ok()?;
    crate::util::read_json(&cache_path(root, &sha)).ok()
}

/// Looks (or takes what was found before, unless `again`).
pub fn find(root: &Root, inst: &Install, kind: &Kind, again: bool) -> Result<Found> {
    let exe = root.resolve(&inst.exe);
    let sha = crate::util::sha256_file(&exe)?;
    if !again {
        if let Ok(f) = crate::util::read_json::<Found>(&cache_path(root, &sha)) {
            return Ok(f);
        }
    }
    let prefix = format!("{}_", kind.prefix());
    let mut found = Found::default();
    let mut seen = BTreeSet::new();
    for doc in doc_files(&exe) {
        if let Ok(text) = crate::util::read_text(&doc) {
            let rows = doc_rows(&text, &prefix);
            if !rows.is_empty() {
                found.sources.push(doc.display().to_string());
            }
            for r in rows {
                if seen.insert(r.name.clone()) {
                    found.vars.push(r);
                }
            }
        }
    }
    if let Ok(bytes) = std::fs::read(&exe) {
        let mut n = 0;
        for name in exe_names(&bytes, &prefix) {
            if seen.insert(name.clone()) {
                n += 1;
                found.vars.push(FoundVar { name, source: "exe".into(), ..Default::default() });
            }
        }
        if n > 0 {
            found.sources.push(exe.display().to_string());
        }
    }
    let mut verbs: Vec<String> = vec![String::new()];
    for list in [Some(&kind.play), kind.translate.as_ref(), kind.preload.as_ref().map(|p| &p.args)]
        .into_iter()
        .flatten()
    {
        if let Some(v) = list.first().filter(|v| !v.starts_with('-') && !v.starts_with('{')) {
            if !verbs.contains(v) {
                verbs.push(v.clone());
            }
        }
    }
    let mut flags_seen = BTreeSet::new();
    for verb in verbs {
        let args: Vec<&str> = if verb.is_empty() { vec!["--help"] } else { vec![verb.as_str(), "--help"] };
        let help = crate::caps::run_help(&exe, &args);
        let flags = help_flags(&help, &verb);
        if !flags.is_empty() {
            found.sources.push(format!("{} {}", exe.file_name().unwrap_or_default().to_string_lossy(), args.join(" ")));
        }
        for f in flags {
            if flags_seen.insert((f.verb.clone(), f.flag.clone())) {
                found.flags.push(f);
            }
        }
    }
    found.vars.sort_by(|a, b| a.name.cmp(&b.name));
    let _ = crate::util::write_json(&cache_path(root, &sha), &found, false);
    crate::log(
        root,
        &format!("options found for {}: {} variables, {} arguments", inst.name, found.vars.len(), found.flags.len()),
    );
    Ok(found)
}

/// `docs\*.md` in the exe's folder and up to three folders above (a `target\release` build).
fn doc_files(exe: &Path) -> Vec<PathBuf> {
    let mut v = vec![];
    for base in exe.ancestors().skip(1).take(4) {
        for d in [base.join("docs"), base.to_path_buf()] {
            if let Ok(rd) = std::fs::read_dir(&d) {
                let mut files: Vec<PathBuf> = rd
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("md")))
                    .collect();
                files.sort();
                v.extend(files);
            }
        }
    }
    v.dedup();
    v
}

/// The table rows that name a variable: `| \`LARP_X\` | values | default | about |`.
pub fn doc_rows(text: &str, prefix: &str) -> Vec<FoundVar> {
    let mut v = vec![];
    for line in text.lines() {
        let l = line.trim();
        if !l.starts_with('|') {
            continue;
        }
        let cells: Vec<String> = l
            .trim_matches('|')
            .split('|')
            .map(|c| c.trim().trim_matches('`').trim().to_string())
            .collect();
        let Some(name) = cells.first() else { continue };
        if !name.starts_with(prefix) || !is_name(name, prefix) {
            continue;
        }
        let clean = |s: &str| s.replace('`', "").trim().to_string();
        let (values, default, about) = match cells.len() {
            0 | 1 => (String::new(), String::new(), String::new()),
            2 => (String::new(), String::new(), clean(&cells[1])),
            3 => (clean(&cells[1]), String::new(), clean(&cells[2])),
            _ => (clean(&cells[1]), clean(&cells[2]), clean(&cells[3..].join(" | "))),
        };
        v.push(FoundVar { name: name.clone(), values, default, about, source: "docs".into() });
    }
    v
}

fn is_name(s: &str, prefix: &str) -> bool {
    s.len() > prefix.len() + 1
        && !s.ends_with('_')
        && s.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

/// Names in the exe's text: runs of `A-Z 0-9 _` that start with the prefix. Texts the
/// compiler packed together (`LARP_ALARP_B`) are split where the prefix starts again.
pub fn exe_names(bytes: &[u8], prefix: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let p = prefix.as_bytes();
    let mut i = 0;
    while i + p.len() <= bytes.len() {
        if &bytes[i..i + p.len()] != p || (i > 0 && is_word(bytes[i - 1]) && !packed(bytes, i, p)) {
            i += 1;
            continue;
        }
        let mut j = i + p.len();
        while j < bytes.len() && (bytes[j].is_ascii_uppercase() || bytes[j].is_ascii_digit() || bytes[j] == b'_') {
            if j > i + p.len() && bytes[j..].starts_with(p) {
                break;
            }
            j += 1;
        }
        if let Ok(s) = std::str::from_utf8(&bytes[i..j]) {
            if is_name(s, prefix) && s.len() <= 64 {
                out.insert(s.to_string());
            }
        }
        i = j.max(i + 1);
    }
    out
}

/// A character a name can have (text before a name in lower case is other packed text).
fn is_word(b: u8) -> bool {
    b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_'
}

/// The prefix at `i` follows another name directly (packed text), not the end of a longer
/// upper-case word (`MYLARP_`).
fn packed(bytes: &[u8], i: usize, p: &[u8]) -> bool {
    let mut s = i;
    while s > 0 && is_word(bytes[s - 1]) && i - s < 64 {
        s -= 1;
    }
    bytes[s..i].windows(p.len()).any(|w| w == p)
}

/// The arguments a help text lists: lines like `  --stream-budget <MB>   What it does`.
pub fn help_flags(help: &str, verb: &str) -> Vec<FoundFlag> {
    let re = Regex::new(r"^\s*(?:-\w,\s*)?(--[a-z0-9][a-z0-9-]*)(?:[ =](<[^>]+>|[A-Z][A-Z_]+))?\s*(.*)$").unwrap();
    let mut v: Vec<FoundFlag> = vec![];
    for line in help.lines() {
        let Some(c) = re.captures(line) else { continue };
        let flag = c[1].to_string();
        if flag == "--help" || flag == "--version" || v.iter().any(|f| f.flag == flag) {
            continue;
        }
        v.push(FoundFlag {
            flag,
            value: c.get(2).map(|m| m.as_str().to_string()).unwrap_or_default(),
            about: c.get(3).map(|m| m.as_str().trim().to_string()).unwrap_or_default(),
            verb: verb.to_string(),
        });
    }
    v
}

/// The variables a layer's `env.ini` sets (beside its exe): `NAME=value` lines. The layer
/// reads them itself and they win over what Vice Deck passes, so the screen warns about them.
pub fn env_ini_values(path: &Path) -> BTreeMap<String, String> {
    crate::util::read_text(path)
        .map(|t| {
            t.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with(';') && !l.starts_with('['))
                .filter_map(|l| l.split_once('='))
                .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documentation_rows_give_name_values_default_and_about() {
        let text = "| Variable | Values | Default | Meaning |\n|---|---|---|---|\n| `LARP_RT` | `off`, `hardware` | `off` | Ray tracing. |\n| `OTHER` | x | y | z |\n";
        let r = doc_rows(text, "LARP_");
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].name, "LARP_RT");
        assert_eq!(r[0].values, "off, hardware");
        assert_eq!(r[0].default, "off");
        assert_eq!(r[0].about, "Ray tracing.");
    }

    #[test]
    fn names_in_the_exe_are_split_where_packed() {
        let bytes = b"valueLARP_GOOD\x00LARP_OWNEDLARP_RT\x00xLARP_FRAME_WARP_\x00MYLARP_NOPE\x00LARP_STREAM_BUDGET_MB\x00";
        let n = exe_names(bytes, "LARP_");
        assert!(n.contains("LARP_OWNED"));
        assert!(n.contains("LARP_RT"));
        assert!(n.contains("LARP_GOOD"));
        assert!(n.contains("LARP_STREAM_BUDGET_MB"));
        assert!(!n.iter().any(|s| s.ends_with('_')));
        assert!(!n.contains("LARP_NOPE"));
    }

    #[test]
    fn help_lines_give_arguments() {
        let help = "Usage: vodka run [OPTIONS]\n\nOptions:\n      --unimplemented        Log calls\n      --stream-budget <MB>   Streaming budget\n  -h, --help                 Print help\n";
        let f = help_flags(help, "run");
        assert_eq!(f.len(), 2);
        assert_eq!(f[1].flag, "--stream-budget");
        assert_eq!(f[1].value, "<MB>");
        assert_eq!(f[1].about, "Streaming budget");
    }
}

#[cfg(test)]
mod on_this_pc {
    use super::*;

    /// `DISCOVER_EXE=<path to a layer exe> DISCOVER_PREFIX=LARP cargo test -- --ignored`
    #[test]
    #[ignore]
    fn finds_options_of_a_real_layer() {
        let Ok(exe) = std::env::var("DISCOVER_EXE") else { return };
        let t = tempfile::tempdir().unwrap();
        let root = Root { exe_dir: t.path().into(), root: t.path().into(), portable: true };
        let kind = Kind {
            prefixes: std::env::var("DISCOVER_PREFIX").into_iter().collect(),
            play: vec!["run".into()],
            translate: Some(vec!["prepare-shaders".into()]),
            ..Default::default()
        };
        let inst = Install { exe, name: "t".into(), ..Default::default() };
        let f = find(&root, &inst, &kind, true).unwrap();
        let docs = f.vars.iter().filter(|v| v.source == "docs").count();
        println!("vars {} (docs {docs}), flags {}: {:?}", f.vars.len(), f.flags.len(), f.flags.iter().map(|x| format!("{} {}", x.verb, x.flag)).collect::<Vec<_>>());
        println!("sources {:?}", f.sources);
        println!("first {:?}", f.vars.iter().take(5).map(|v| &v.name).collect::<Vec<_>>());
    }
}
