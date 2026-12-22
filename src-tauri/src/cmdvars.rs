//! Variables that a layer's own .cmd and .bat files set. The files are read as text and never run,
//! so only plain lines count: `set "NAME=value"`, `set NAME=value` and
//! `if not defined NAME set "NAME=value"`. What depends on anything else (a block, another `if`,
//! a question, a sum, a subroutine) is listed as not understood instead of guessed.
use regex::Regex;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// One line that sets a variable in a way that can't be told from the text.
#[derive(Clone, Debug, PartialEq)]
pub struct Unread {
    pub name: String,
    pub line: usize,
    pub text: String,
}

/// What one script sets.
#[derive(Clone, Debug, Default)]
pub struct Script {
    pub vars: BTreeMap<String, String>,
    pub unread: Vec<Unread>,
}

/// A variable offered for a new layer.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub name: String,
    pub value: String,
    pub file: String,
    /// Already in the layer's extra environment (from its settings script).
    pub on: bool,
}

/// A line of a script to look at by hand.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotRead {
    pub file: String,
    pub line: usize,
    pub text: String,
}

/// Windows' own folders, which scripts build paths from.
const WINDOWS: [&str; 8] =
    ["LOCALAPPDATA", "APPDATA", "USERPROFILE", "PROGRAMFILES", "PROGRAMDATA", "SYSTEMDRIVE", "TEMP", "NUMBER_OF_PROCESSORS"];
const LARGEST: u64 = 256 << 10;
const MOST_FILES: usize = 40;

/// The .cmd and .bat files directly in `dir`, by name.
pub fn scripts_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.metadata().is_ok_and(|m| m.is_file() && m.len() <= LARGEST))
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("cmd") || x.eq_ignore_ascii_case("bat")))
        .collect();
    v.sort();
    v.truncate(MOST_FILES);
    v
}

pub fn read(path: &Path, known: &BTreeMap<String, String>) -> Script {
    let text = crate::util::read_text(path).unwrap_or_default();
    parse(&text, path.parent().unwrap_or(Path::new(".")), known)
}

/// `starts` at the front of `s` as a whole word, letter case aside: what follows it.
fn after<'a>(s: &'a str, starts: &str) -> Option<&'a str> {
    let rest = s.get(starts.len()..).filter(|_| s[..starts.len()].eq_ignore_ascii_case(starts))?;
    rest.starts_with([' ', '\t']).then(|| rest.trim_start())
}

fn find_var<'a>(vars: &'a BTreeMap<String, String>, name: &str) -> Option<&'a String> {
    vars.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v)
}

/// `value` with `%~dp0` and `%NAME%` filled in; None when some part isn't known.
fn expand(value: &str, dir: &Path, vars: &BTreeMap<String, String>, known: &BTreeMap<String, String>) -> Option<String> {
    let mut out = String::new();
    let mut rest = value;
    while let Some(i) = rest.find('%') {
        out += &rest[..i];
        rest = &rest[i + 1..];
        if let Some(r) = rest.strip_prefix('%') {
            out.push('%');
            rest = r;
        } else if let Some(r) = rest.get(4..).filter(|_| rest[..4].eq_ignore_ascii_case("~dp0")) {
            out += &format!("{}\\", dir.display());
            rest = r.strip_prefix('\\').unwrap_or(r);
        } else {
            let end = rest.find('%')?;
            let name = &rest[..end];
            let windows = || WINDOWS.iter().any(|w| w.eq_ignore_ascii_case(name)).then(|| std::env::var(name).ok()).flatten();
            out += &find_var(vars, name).or_else(|| find_var(known, name)).cloned().or_else(windows)?;
            rest = &rest[end + 1..];
        }
    }
    Some(out + rest)
}

/// `NAME=value` after `set`, and what follows the statement on the line.
fn assignment(s: &str) -> Option<(&str, &str, &str)> {
    let (body, rest) = if let Some(q) = s.strip_prefix('"') {
        static NEXT: OnceLock<Regex> = OnceLock::new();
        let next = NEXT.get_or_init(|| Regex::new(r#""\s*&"#).unwrap());
        // cmd takes the last quote of the statement.
        let end = next.find(q).map(|m| m.start()).or_else(|| q.rfind('"'))?;
        (&q[..end], &q[end + 1..])
    } else {
        let end = s.find('&').unwrap_or(s.len());
        (s[..end].trim_end(), &s[end..])
    };
    let (name, value) = body.split_once('=')?;
    let name = name.trim();
    let plain = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    plain.then_some((name, value, rest.trim_start().trim_start_matches('&').trim_start()))
}

/// What the script `text`, kept in `dir`, sets. `known`: values it can use from another script.
pub fn parse(text: &str, dir: &Path, known: &BTreeMap<String, String>) -> Script {
    static SETS: OnceLock<Regex> = OnceLock::new();
    let sets = SETS.get_or_init(|| Regex::new(r#"(?i)\bset\s+(?:/[ap]\s+)?"?\s*([A-Za-z_][A-Za-z0-9_]*)\s*[-+*/|&^]?="#).unwrap());
    let mut out = Script::default();
    let (mut depth, mut subroutine) = (0usize, false);
    for (n, whole) in text.lines().enumerate() {
        let mut s = whole.trim().trim_start_matches('@').trim_start();
        let comment = s.starts_with("::") || s.eq_ignore_ascii_case("rem") || after(s, "rem").is_some();
        if s.is_empty() || comment {
            continue;
        }
        if s.starts_with(':') {
            // From here on the lines may run at another time, or never.
            subroutine = true;
            continue;
        }
        if let Some(r) = s.strip_prefix(')') {
            depth = depth.saturating_sub(1);
            s = r.trim_start();
        } else if depth > 0 && s.matches(')').count() > s.matches('(').count() {
            depth -= 1;
        }
        let in_doubt = depth > 0 || subroutine;
        if s.ends_with('(') {
            depth += 1;
        }
        let echo = after(s, "echo").is_some() || s.to_ascii_lowercase().starts_with("echo.");
        if echo && !s.contains('&') {
            continue;
        }
        // Statements of the line that are plain, one after another.
        let mut left = s;
        while !in_doubt {
            // `if not defined NAME`: a default, used unless the script has set it already.
            let (mut rest, mut has_value) = (left, false);
            while let Some((name, r)) = after(rest, "if")
                .and_then(|r| after(r, "not"))
                .and_then(|r| after(r, "defined"))
                .and_then(|r| r.split_once([' ', '\t']))
            {
                has_value |= find_var(&out.vars, name).is_some();
                rest = r.trim_start();
            }
            let Some((name, value, next)) = after(rest, "set").and_then(assignment) else { break };
            if !has_value {
                match expand(value, dir, &out.vars, known) {
                    Some(v) => {
                        out.vars.retain(|k, _| !k.eq_ignore_ascii_case(name));
                        if !v.is_empty() {
                            out.vars.insert(name.to_string(), v);
                        }
                    }
                    None => out.unread.push(Unread { name: name.into(), line: n + 1, text: s.into() }),
                }
            }
            left = next;
        }
        for c in sets.captures_iter(left) {
            out.unread.push(Unread { name: c[1].to_string(), line: n + 1, text: s.into() });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_text(t: &str) -> Script {
        parse(t, Path::new(r"C:\Layers\x"), &BTreeMap::from([("LARP_HOME".to_string(), r"D:\home".to_string())]))
    }

    #[test]
    fn plain_lines_are_read() {
        let s = read_text(concat!(
            "@echo off\r\nrem set \"LARP_A=0\"\r\n:: set LARP_A=0\r\n",
            "@set \"LARP_A=1\"\r\nSET LARP_B=two words  \r\n",
            "set \"LARP_DIR=%~dp0target\\x\"\r\nset \"LARP_SUB=%LARP_DIR%\\y\"\r\n",
            "set \"LARP_H=%larp_home%\\z\"\r\nset \"LARP_P=50%%\"\r\n",
            "if not defined LARP_C set \"LARP_C=3\"\r\nif not defined LARP_A set \"LARP_A=9\"\r\n",
            "if not defined LARP_LOG if not defined RUST_LOG set \"LARP_LOG=warn\"\r\n",
            "set \"LARP_D=1\" & set \"LARP_E=2\"\r\nset \"LARP_GONE=1\"\r\nset \"LARP_GONE=\"\r\n",
            "echo set \"LARP_F=1\"\r\n",
        ));
        assert_eq!(s.unread, []);
        let v: Vec<String> = s.vars.iter().map(|(k, v)| format!("{k}={v}")).collect();
        assert_eq!(v, [
            "LARP_A=1", "LARP_B=two words", "LARP_C=3", "LARP_D=1", r"LARP_DIR=C:\Layers\x\target\x", "LARP_E=2",
            r"LARP_H=D:\home\z", "LARP_LOG=warn", "LARP_P=50%", r"LARP_SUB=C:\Layers\x\target\x\y",
        ]);
    }

    #[test]
    fn what_depends_on_something_else_is_only_listed() {
        let s = read_text(concat!(
            "set \"LARP_KEEP=1\"\n",
            "if exist x.txt set \"LARP_KEEP=2\"\n",
            "if /i \"%~1\"==\"fast\" (\n  set \"LARP_FAST=1\"\n) else (\n  set \"LARP_FAST=0\"\n)\n",
            "set /p LARP_RES=<size.txt\nset /a \"LARP_N=4*2\"\n",
            "set \"LARP_ARG=%~1\"\nset \"LARP_CUT=%LARP_KEEP:~0,1%\"\n",
            "if errorlevel 2 (set \"LARP_PICK=2\") else (set \"LARP_PICK=1\")\n",
            "if not exist y.exe (echo Missing. & exit /b 1)\n",
            "set \"LARP_AFTER=1\"\ngoto :eof\n:sub\nset \"LARP_SUB=1\"\n",
        ));
        let v: Vec<String> = s.vars.iter().map(|(k, v)| format!("{k}={v}")).collect();
        assert_eq!(v, ["LARP_AFTER=1", "LARP_KEEP=1"]);
        let u: Vec<(&str, usize)> = s.unread.iter().map(|u| (u.name.as_str(), u.line)).collect();
        assert_eq!(u, [
            ("LARP_KEEP", 2), ("LARP_FAST", 4), ("LARP_FAST", 6), ("LARP_RES", 8), ("LARP_N", 9), ("LARP_ARG", 10),
            ("LARP_CUT", 11), ("LARP_PICK", 12), ("LARP_PICK", 12), ("LARP_SUB", 17),
        ]);
    }

    #[test]
    fn odd_text_does_no_harm() {
        for t in ["set", "set ", "set \"", "set \"A", "if not defined", "if not defined A", "%", "set \"A=%\"", "set A=é%~d", ")", "((", "é", "sét x=1"] {
            read_text(t);
        }
    }
}
