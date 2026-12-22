//! errors.json (spec 16): match a run's exit code and log against known failures.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ErrorEntry {
    pub id: String,
    pub codes: Vec<serde_json::Value>,
    pub log_patterns: Vec<String>,
    pub kinds: Vec<String>,
    pub title: String,
    pub causes: Vec<String>,
    pub steps: Vec<String>,
    pub actions: Vec<String>,
    pub source: String,
    /// The crash's module (substring, any case), from the crash record. An entry with fault
    /// modules or offsets matches only a crash at one of them.
    pub fault_modules: Vec<String>,
    /// Offsets in the game's own code (`larp-image-*.dll`), hex.
    pub fault_offsets: Vec<String>,
    /// Modules that called one another, the crash first, as neighbours in the crash record's stack.
    /// An entry with them matches only such a crash.
    pub fault_stack: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ErrorDb {
    pub version: u32,
    pub entries: Vec<ErrorEntry>,
}

/// Whether the frames of a crash record (`#1  module.dll+0x1f`) go through `modules`, one right
/// after another.
fn stack_has(record: &str, modules: &[String]) -> bool {
    let frames: Vec<&str> = record
        .lines()
        .filter_map(|l| l.trim().strip_prefix('#')?.split_once(' '))
        .map(|(_, at)| at.trim().split_once("+0x").map_or("", |(module, _)| module))
        .collect();
    frames
        .windows(modules.len())
        .any(|w| w.iter().zip(modules).all(|(a, b)| a.eq_ignore_ascii_case(b)))
}

fn code_matches(v: &serde_json::Value, code: i32) -> bool {
    match v {
        serde_json::Value::Number(n) => n.as_i64() == Some(code as i64),
        serde_json::Value::String(s) => {
            let s = s.trim();
            match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
                Some(h) => u32::from_str_radix(h, 16)
                    .map(|x| x == code as u32)
                    .unwrap_or(false),
                None => s.parse::<i64>().map(|x| x == code as i64).unwrap_or(false),
            }
        }
        _ => false,
    }
}

impl ErrorDb {
    /// Entries matching the run, best first: a crash site with its code, then the exit code,
    /// then a crash site alone, then the log or crash record text.
    pub fn matches(&self, kind: &str, code: Option<i32>, log_tail: &str) -> Vec<ErrorEntry> {
        self.matches_crash(kind, code, log_tail, None)
    }

    pub fn matches_crash(
        &self,
        kind: &str,
        code: Option<i32>,
        log_tail: &str,
        crash: Option<&str>,
    ) -> Vec<ErrorEntry> {
        let site = crash.and_then(crate::output::fault_site);
        let text_has = |p: &str| {
            !p.is_empty() && (log_tail.contains(p) || crash.is_some_and(|c| c.contains(p)))
        };
        let mut scored: Vec<(u32, &ErrorEntry)> = vec![];
        for e in &self.entries {
            if !e.kinds.is_empty() && !e.kinds.iter().any(|k| k == kind) {
                continue;
            }
            let by_code =
                code.is_some_and(|c| c != 0 && e.codes.iter().any(|v| code_matches(v, c)));
            let wants_stack = !e.fault_stack.is_empty();
            let by_stack = wants_stack && crash.is_some_and(|c| stack_has(c, &e.fault_stack));
            let wants_site = wants_stack || !e.fault_modules.is_empty() || !e.fault_offsets.is_empty();
            let by_site = by_stack || site.as_ref().is_some_and(|(module, offset)| {
                let m = module.to_ascii_lowercase();
                e.fault_modules
                    .iter()
                    .any(|f| m.contains(&f.to_ascii_lowercase()))
                    || (m.starts_with("larp-image-")
                        && e.fault_offsets.iter().any(|o| {
                            u64::from_str_radix(o.trim_start_matches("0x"), 16).ok()
                                == Some(*offset)
                        }))
            });
            if wants_site && !by_site {
                continue;
            }
            let by_log = e.log_patterns.iter().any(|p| text_has(p));
            let score = match (by_site, by_code, by_log) {
                (true, true, _) => 0,
                (false, true, _) => 1,
                (true, false, _) => 2,
                (false, false, true) => 3,
                _ => continue,
            };
            scored.push((score, e));
        }
        scored.sort_by_key(|s| s.0);
        scored.into_iter().map(|s| s.1.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn device_removed() {
        let db: ErrorDb = serde_json::from_str(include_str!("../defaults/errors.json")).unwrap();
        let m = db.matches("vodka", Some(-2005270523), "");
        assert_eq!(m[0].id, "device-removed");
        let m = db.matches("larp", Some(0), "blah os error 1455 blah");
        assert_eq!(m[0].id, "page-file");
        assert!(db.matches("vodka", Some(0), "").is_empty());
    }

    #[test]
    fn crash_sites() {
        let db: ErrorDb = serde_json::from_str(include_str!("../defaults/errors.json")).unwrap();
        let rec = |site: &str| format!("larp: unhandled exception 0x80000003 at {site}\n  #0 x");
        let bp = 0x8000_0003u32 as i32;
        let m = db.matches_crash(
            "vodka",
            Some(bp),
            "",
            Some(&rec("larp-image-b99f876b74d4a77f.dll+0x3e42541")),
        );
        assert_eq!(m[0].id, "missing-ttdb");
        assert!(
            m.iter().any(|e| e.id == "breakpoint"),
            "the generic entry still shows, after"
        );
        // An archive the game could not unpack, as VODKA 0.9.0's launcher reads it.
        let m = db.matches_crash("vodka", Some(bp), "", Some(&rec("larp-image-x.dll+0x1330a44")));
        assert_eq!(m[0].id, "damaged-rpf");
        // A site entry never matches another site.
        let m = db.matches_crash("vodka", Some(bp), "", Some(&rec("larp-image-x.dll+0x1")));
        assert!(!m.iter().any(|e| e.id == "missing-ttdb"));
        let av = 0xC000_0005u32 as i32;
        let m = db.matches_crash(
            "vodka",
            Some(av),
            "",
            Some("larp: unhandled exception 0xc0000005 at nvwgf2umx.dll+0x77"),
        );
        assert_eq!(m[0].id, "crash-nvidia-fg");
        let stack = |second: &str| {
            format!("larp: unhandled exception 0xc0000005 at 0x7ffb522b0000\n  r8 0x5 r9 0x6\n  #0  0x7ffb522b0000\n  #1  NvPresent64.dll+0x388d1\n  #2  {second}+0x71ffb\n  #3  sl.dlss_g.dll+0x6756c\n")
        };
        let m = db.matches_crash("vodka", Some(av), "", Some(&stack("RTSSHooks64.dll")));
        assert_eq!(m[0].id, "rtss-dlss-fg");
        let m = db.matches_crash("vodka", Some(av), "", Some(&stack("other.dll")));
        assert!(!m.iter().any(|e| e.id == "rtss-dlss-fg"));
        assert!(!db.matches("vodka", Some(av), "RTSSHooks64.dll+0x1").iter().any(|e| e.id == "rtss-dlss-fg"));
        // VODKA 0.9.0 refuses older shader files with exit code 1 and this line.
        let m = db.matches("vodka", Some(1), "Error: Incompatible lighting-tile shaders: pre-v0.9.0 shaders use an 8-bit tile layout.");
        assert_eq!(m[0].id, "shader-pack-mismatch");
        let m = db.matches_crash("larp", Some(1), "LLVM ERROR: out of memory", None);
        assert_eq!(m[0].id, "out-of-memory");
        let m = db.matches_crash(
            "vodka",
            Some(0),
            "",
            Some("larp: host GPU failure ... (0x887A0005)"),
        );
        assert_eq!(
            m[0].id, "device-removed",
            "patterns are looked for in the crash record too"
        );
    }
}
