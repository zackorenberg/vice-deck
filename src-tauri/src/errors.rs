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
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ErrorDb {
    pub version: u32,
    pub entries: Vec<ErrorEntry>,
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
    /// Entries matching the run, best first: exit code matches before log-only matches.
    pub fn matches(&self, kind: &str, code: Option<i32>, log_tail: &str) -> Vec<ErrorEntry> {
        let mut scored: Vec<(u32, &ErrorEntry)> = vec![];
        for e in &self.entries {
            if !e.kinds.is_empty() && !e.kinds.iter().any(|k| k == kind) {
                continue;
            }
            let by_code =
                code.is_some_and(|c| c != 0 && e.codes.iter().any(|v| code_matches(v, c)));
            let by_log = e
                .log_patterns
                .iter()
                .any(|p| !p.is_empty() && log_tail.contains(p.as_str()));
            if by_code || by_log {
                scored.push((if by_code { 0 } else { 1 }, e));
            }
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
}
