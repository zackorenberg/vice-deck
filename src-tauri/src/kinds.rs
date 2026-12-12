//! layer_kinds.json (spec 7.4): what differs between larp, VODKA and forks, as data.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Preload {
    /// `watch-log`: run normally and stop after `doneLine` + `settleSeconds`.
    /// `env-exit`: set `env`; the layer exits by itself after `doneLine`.
    pub mode: String,
    pub done_line: String,
    pub settle_seconds: u64,
    pub env: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProgressRule {
    pub pattern: String,
    pub fields: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Kind {
    pub label: String,
    pub process_name: String,
    pub play: Vec<String>,
    pub preload: Option<Preload>,
    pub translate: Option<Vec<String>>,
    pub nv_profile: Option<Vec<String>>,
    pub bindings_env: Option<String>,
    pub bindings_file: Option<String>,
    pub progress: Vec<ProgressRule>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Kinds {
    pub version: u32,
    pub kinds: BTreeMap<String, Kind>,
}

impl Kinds {
    pub fn process_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .kinds
            .values()
            .map(|k| k.process_name.clone())
            .filter(|n| !n.is_empty())
            .collect();
        v.sort();
        v.dedup();
        v
    }
}
