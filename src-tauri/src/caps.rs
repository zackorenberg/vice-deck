//! What a layer's exe can do, beyond its kind: its version (for options and console profiles
//! that came in a given release) and whether its shader preparation takes the console flag.
//! The flag is checked once per exe by running `<exe> prepare-shaders --help`, and kept by the
//! exe's SHA-256 in `schemas\caps-<sha>.json`, like the settings lists.
use crate::kinds::{Kind, Ver, parse_ver};
use crate::store::{Install, Root};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Probe {
    /// The exe's translate help lists the console flag.
    pub console_flag: bool,
    /// Its help lists the preload's command (`preload.needsCommand`); None: not asked.
    pub preload: Option<bool>,
}

/// What the launcher knows about one layer exe.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Caps {
    /// `0.8.0`, from SOURCE-COMMIT.txt, the layer's name or its folder; else implied by the
    /// probe; None when unknown.
    pub version: Option<String>,
    /// The probe's answer: None until it has run (or for a kind that doesn't need it).
    pub console_flag: Option<bool>,
    /// Some(false): this exe has no preparation of its own (known once it was asked).
    pub preload: Option<bool>,
}

impl Caps {
    pub fn ver(&self) -> Option<Ver> {
        self.version.as_deref().and_then(parse_ver)
    }
}

type Key = (PathBuf, u64, Option<SystemTime>);

fn memo() -> &'static Mutex<HashMap<Key, Probe>> {
    static M: OnceLock<Mutex<HashMap<Key, Probe>>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(HashMap::new()))
}

fn key(exe: &Path) -> Option<Key> {
    let m = std::fs::metadata(exe).ok()?;
    Some((exe.to_path_buf(), m.len(), m.modified().ok()))
}

/// The version a layer's own files give: SOURCE-COMMIT.txt, a release's SOURCE.txt (first line)
/// or build-info.json.
fn version_in(dir: &Path) -> Option<Ver> {
    let first = |name: &str| {
        let t = std::fs::read_to_string(dir.join(name)).ok()?;
        t.lines().next().and_then(parse_ver)
    };
    first("SOURCE-COMMIT.txt").or_else(|| first("SOURCE.txt")).or_else(|| {
        let v: serde_json::Value = crate::util::read_json(&dir.join("build-info.json")).ok()?;
        parse_ver(v.get("version")?.as_str()?)
    })
}

/// The version written in the layer's files beside the exe or in a folder above it (a source
/// build's exe sits in `target\release`), else in the layer's name or the exe's path.
pub fn version_of(exe: &Path, name: &str) -> Option<Ver> {
    let mut dir = exe.parent();
    for _ in 0..4 {
        let Some(d) = dir else { break };
        if let Some(v) = version_in(d) {
            return Some(v);
        }
        dir = d.parent();
    }
    parse_ver(name).or_else(|| parse_ver(&exe.display().to_string()))
}

/// The probe result kept for this exe, if it has run (in memory, else on disk).
fn cached(root: &Root, exe: &Path) -> Option<Probe> {
    let k = key(exe)?;
    if let Some(p) = memo().lock().unwrap().get(&k) {
        return Some(p.clone());
    }
    let sha = crate::util::sha256_file(exe).ok()?;
    let p: Probe = crate::util::read_json(&probe_path(root, &sha)).ok()?;
    memo().lock().unwrap().insert(k, p.clone());
    Some(p)
}

fn probe_path(root: &Root, sha: &str) -> PathBuf {
    root.root.join("schemas").join(format!("caps-{sha}.json"))
}

/// Runs `<exe> <translate verb> --help` (10 s at most, no window) and keeps what it says.
/// A probe that fails counts as "no console flag".
pub fn probe(root: &Root, exe: &Path, kind: &Kind) -> Probe {
    if let Some(p) = cached(root, exe).filter(|p| !unasked(p, kind)) {
        return p;
    }
    let flag = kind
        .translate_capabilities
        .as_ref()
        .map(|c| c.console_flag.clone())
        .unwrap_or_default();
    let verb = kind
        .translate
        .as_ref()
        .and_then(|t| t.first().cloned())
        .unwrap_or_default();
    let help = if flag.is_empty() || verb.is_empty() {
        String::new()
    } else {
        run_help(exe, &[verb.as_str(), "--help"])
    };
    let command = needed_command(kind);
    let p = Probe {
        console_flag: !flag.is_empty() && help.contains(&flag),
        preload: command.and_then(|c| lists_command(&run_help(exe, &["--help"]), c)),
    };
    if let Some(k) = key(exe) {
        memo().lock().unwrap().insert(k, p.clone());
    }
    if let Ok(sha) = crate::util::sha256_file(exe) {
        let _ = crate::util::write_json(&probe_path(root, &sha), &p, false);
    }
    crate::log(
        root,
        &format!(
            "probe {} {verb} --help: console flag listed = {}, preload command = {:?}",
            exe.display(),
            p.console_flag,
            p.preload
        ),
    );
    p
}

/// The command the kind's preload depends on, when it names one.
fn needed_command(kind: &Kind) -> Option<&str> {
    kind.preload.as_ref().map(|p| p.needs_command.as_str()).filter(|c| !c.is_empty())
}

/// Whether the exe still has to be asked something for this kind.
fn unasked(p: &Probe, kind: &Kind) -> bool {
    needed_command(kind).is_some() && p.preload.is_none()
}

/// Whether anything about this kind's exes is found out by asking them.
pub fn asks(kind: &Kind) -> bool {
    kind.translate_capabilities.is_some() || needed_command(kind).is_some()
}

/// Whether a `--help` has a line that starts with the command. None when there is no help to go
/// by (the exe didn't start): nothing is taken away then.
fn lists_command(help: &str, command: &str) -> Option<bool> {
    let mut words = help.lines().filter_map(|l| l.split_whitespace().next()).peekable();
    words.peek()?;
    Some(words.any(|w| w == command))
}

/// Takes the preparation out of a kind for an exe that has none. Asks the exe the first time.
pub fn without_missing(root: &Root, exe: &Path, kind: &mut Kind) {
    if needed_command(kind).is_some() && exe.is_file() && probe(root, exe, kind).preload == Some(false) {
        kind.preload = None;
        kind.prepare = None;
        kind.preload_modes.clear();
    }
}

pub fn run_help(exe: &Path, args: &[&str]) -> String {
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let Ok(mut child) = cmd.spawn() else {
        return String::new();
    };
    let read = |r: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut s = String::new();
            if let Some(mut r) = r {
                let mut b = vec![];
                let _ = r.read_to_end(&mut b);
                s = String::from_utf8_lossy(&b).into_owned();
            }
            s
        })
    };
    let out = read(child.stdout.take().map(|x| Box::new(x) as Box<dyn Read + Send>));
    let err = read(child.stderr.take().map(|x| Box::new(x) as Box<dyn Read + Send>));
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < Duration::from_secs(10) => {
                std::thread::sleep(Duration::from_millis(100))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }
    format!(
        "{}\n{}",
        out.join().unwrap_or_default(),
        err.join().unwrap_or_default()
    )
}

/// What is known about an install's exe now, without running it (`probe` first to know more).
pub fn caps(root: &Root, inst: &Install, kind: Option<&Kind>) -> Caps {
    let exe = root.resolve(&inst.exe);
    let probe = kind
        .filter(|k| asks(k))
        .and_then(|k| cached(root, &exe).filter(|p| !unasked(p, k)));
    let mut ver = version_of(&exe, &inst.name);
    if ver.is_none() {
        // A help that lists the console flag means a layer at least as new as the flag.
        if let (Some(p), Some(c)) = (
            &probe,
            kind.and_then(|k| k.translate_capabilities.as_ref()),
        ) {
            if p.console_flag {
                ver = parse_ver(&c.console_flag_since);
            }
        }
    }
    Caps {
        version: ver.map(|(a, b, c)| format!("{a}.{b}.{c}")),
        preload: probe.as_ref().and_then(|p| p.preload),
        console_flag: probe.filter(|_| kind.is_some_and(|k| k.translate_capabilities.is_some())).map(|p| p.console_flag),
    }
}

/// The install's version, running the probe when it can't be read otherwise.
pub fn version(root: &Root, inst: &Install, kind: &Kind) -> Option<Ver> {
    let exe = root.resolve(&inst.exe);
    if let Some(v) = version_of(&exe, &inst.name) {
        return Some(v);
    }
    if kind.translate_capabilities.is_some() && exe.is_file() {
        probe(root, &exe, kind);
    }
    caps(root, inst, Some(kind)).ver()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_from_source_commit_name_or_path() {
        let t = tempfile::tempdir().unwrap();
        let exe = t.path().join("vodka-v0.8.0").join("target").join("release");
        std::fs::create_dir_all(&exe).unwrap();
        std::fs::write(
            t.path().join("vodka-v0.8.0").join("SOURCE-COMMIT.txt"),
            "VODKA v0.8.0 (7fc1ea06e380a0159d895c24743615d24f23bcdc), skuza-oss/vodka\n",
        )
        .unwrap();
        let exe = exe.join("vodka.exe");
        assert_eq!(version_of(&exe, "VODKA"), Some((0, 8, 0)));
        let other = t.path().join("x").join("vodka.exe");
        assert_eq!(version_of(&other, "VODKA v0.7.6"), Some((0, 7, 6)));
        assert_eq!(version_of(&other, "VODKA"), None);
        // A release's own files.
        let rel = t.path().join("suspect");
        std::fs::create_dir_all(&rel).unwrap();
        let exe = rel.join("victory-suspect.exe");
        std::fs::write(rel.join("build-info.json"), r#"{ "project": "victory-suspect", "version": "1.2.0" }"#).unwrap();
        assert_eq!(version_of(&exe, "S"), Some((1, 2, 0)));
        std::fs::write(rel.join("SOURCE.txt"), "VIctory Suspect 1.0.4, commit 87c2568b\n").unwrap();
        assert_eq!(version_of(&exe, "S"), Some((1, 0, 4)));
    }

    #[test]
    fn a_command_is_looked_for_at_the_start_of_a_line() {
        let help = "Usage: victory.exe <COMMAND>\n\nCommands:\n  run      Run it (no preload first)\n  preload  Make the pipelines\n";
        assert_eq!(lists_command(help, "preload"), Some(true));
        assert_eq!(lists_command(&help.replace("  preload ", "  warm "), "preload"), Some(false));
        assert_eq!(lists_command("\n", "preload"), None, "it said nothing: nothing is known");
    }

    #[test]
    fn a_layer_without_the_command_has_no_preparation() {
        let t = tempfile::tempdir().unwrap();
        let root = Root { exe_dir: t.path().into(), root: t.path().into(), portable: true };
        let kinds = crate::kinds::Kinds::built_in();
        for (has, name) in [(true, "a.exe"), (false, "b.exe")] {
            let exe = t.path().join(name);
            std::fs::write(&exe, name).unwrap();
            memo().lock().unwrap().insert(key(&exe).unwrap(), Probe { preload: Some(has), ..Default::default() });
            let mut k = kinds.kinds["victory"].clone();
            without_missing(&root, &exe, &mut k);
            assert_eq!((k.preload.is_some(), k.prepare.is_some()), (has, has));
        }
    }
}
