//! chapters.json: chapter list, percentage bands and autosave rules (spec 8.3, 8.4).
use anyhow::Result;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TitleRule {
    Exact(String),
    Regex { regex: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Chapter {
    pub name: String,
    #[serde(default)]
    pub titles: Vec<TitleRule>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Band {
    pub label: String,
    pub from: f64,
    pub to: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AutosaveRule {
    /// `title` (regex on the full title) or `slot` (regex on the slot name, e.g. `^SARC0015$`).
    pub by: String,
    pub pattern: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Chapters {
    pub version: u32,
    #[serde(default, rename = "_note", skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default)]
    pub chapters: Vec<Chapter>,
    #[serde(default)]
    pub bands: Vec<Band>,
    #[serde(default)]
    pub autosave: Vec<AutosaveRule>,
}

/// Case, curly apostrophes and runs of spaces do not count.
pub fn normalize(s: &str) -> String {
    let s = s
        .replace(['\u{2019}', '\u{2018}', '`'], "'")
        .replace(['\u{201C}', '\u{201D}'], "\"");
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Placement {
    /// Chapter name, or the band label prefixed with "≈ ".
    pub group: String,
    /// Sort key: chapter index (0..n), then bands after (1000 + band index), unknown last.
    pub order: u32,
    pub matched: bool,
}

impl Chapters {
    pub fn load(path: &Path) -> Result<Chapters> {
        crate::util::read_json(path)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        crate::util::write_json(path, self, true)
    }

    pub fn place(&self, mission: &str, percent: Option<f64>) -> Placement {
        let m = normalize(mission);
        for (i, c) in self.chapters.iter().enumerate() {
            for t in &c.titles {
                let hit = match t {
                    TitleRule::Exact(s) => normalize(s) == m,
                    TitleRule::Regex { regex } => Regex::new(&format!("(?i){regex}"))
                        .map(|r| r.is_match(mission))
                        .unwrap_or(false),
                };
                if hit {
                    return Placement {
                        group: c.name.clone(),
                        order: i as u32,
                        matched: true,
                    };
                }
            }
        }
        if let Some(p) = percent {
            for (i, b) in self.bands.iter().enumerate() {
                if p >= b.from && p < b.to {
                    return Placement {
                        group: format!("≈ {}", b.label),
                        order: 1000 + i as u32,
                        matched: false,
                    };
                }
            }
        }
        Placement {
            group: "Unknown".into(),
            order: u32::MAX,
            matched: false,
        }
    }

    pub fn is_autosave(&self, title: &str, slot: &str) -> bool {
        self.autosave.iter().any(|r| {
            let subject = if r.by == "slot" { slot } else { title };
            Regex::new(&r.pattern)
                .map(|re| re.is_match(subject))
                .unwrap_or(false)
        })
    }

    /// Add a mission title to a chapter (removing it from any other first).
    pub fn assign(&mut self, mission: &str, chapter: &str) {
        let m = normalize(mission);
        for c in &mut self.chapters {
            c.titles
                .retain(|t| !matches!(t, TitleRule::Exact(s) if normalize(s) == m));
        }
        if let Some(c) = self.chapters.iter_mut().find(|c| c.name == chapter) {
            c.titles.push(TitleRule::Exact(mission.to_string()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shipped_list_places_missions() {
        let c: Chapters = serde_json::from_str(include_str!("../defaults/chapters.json")).unwrap();
        assert_eq!(
            c.place("Just a Scratch", Some(3.96)).group,
            "Chapter 1: Just Like Paradise"
        );
        assert_eq!(c.place("Girls\u{2019} Trip", None).order, 1);
        let p = c.place("Don Gone", Some(19.8));
        assert!(!p.matched);
        assert_eq!(p.group, "≈ 0-20 %");
        assert!(c.is_autosave("(Autosave) Don Gone", "SARC0015"));
        assert!(!c.is_autosave("Don Gone", "SARC0012"));
        let mut c = c;
        c.assign("Don Gone", "Chapter 1: Just Like Paradise");
        assert!(c.place("don gone", None).matched);
    }
}
