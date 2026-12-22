//! chapters.json: chapter list, percentage bands and autosave rules (spec 8.3, 8.4).
use anyhow::Result;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// The version of chapters.json this launcher ships.
const NEWEST: u64 = 2;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TitleRule {
    Exact(String),
    Regex { regex: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Chapter {
    pub name: String,
    /// Main story and mandatory short tasks, in story order.
    #[serde(default)]
    pub titles: Vec<TitleRule>,
    /// Optional and missable story jobs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub optional: Vec<TitleRule>,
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

/// Case, punctuation and spacing do not count: "Photo/Shoot" = "photo shoot",
/// "Girls’ Trip" = "Girls Trip", "Hey Arnold!" = "hey arnold".
pub fn normalize(s: &str) -> String {
    let s: String = s
        .chars()
        .filter(|c| !matches!(c, '\'' | '\u{2019}' | '\u{2018}' | '`'))
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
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
        crate::util::read_json_up_to(path, NEWEST)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        crate::util::write_json(path, self, true)
    }

    /// The chapter index a mission name belongs to (main or optional).
    pub fn chapter_of(&self, mission: &str) -> Option<usize> {
        let m = normalize(mission);
        if m.is_empty() {
            return None;
        }
        self.chapters.iter().position(|c| {
            c.titles
                .iter()
                .chain(&c.optional)
                .any(|t| rule_hits(t, mission, &m))
        })
    }

    /// One save on its own: by mission name, else by the percentage bands.
    pub fn place(&self, mission: &str, percent: Option<f64>) -> Placement {
        self.place_all(&[(mission.to_string(), percent)]).remove(0)
    }

    /// Place one player's saves. A save whose mission is listed goes in its chapter. One that
    /// isn't is placed by its completion % against the saves that were: between two saves of
    /// the same chapter it is that chapter, between chapters it is "Chapter 2 to 3". Only with
    /// no placed save to compare with do the fixed % bands apply.
    pub fn place_all(&self, items: &[(String, Option<f64>)]) -> Vec<Placement> {
        let found: Vec<Option<usize>> = items.iter().map(|(m, _)| self.chapter_of(m)).collect();
        let known: Vec<(f64, usize)> = items
            .iter()
            .zip(&found)
            .filter_map(|((_, p), c)| Some(((*p)?, (*c)?)))
            .collect();
        let num = |i: usize| -> String {
            let n = &self.chapters[i].name;
            n.split(':').next().unwrap_or(n).trim().to_string()
        };
        let last = self.chapters.len().saturating_sub(1);
        items
            .iter()
            .zip(&found)
            .map(|((_, percent), c)| {
                if let Some(i) = c {
                    return Placement {
                        group: self.chapters[*i].name.clone(),
                        order: *i as u32 * 10,
                        matched: true,
                    };
                }
                let Some(p) = *percent else {
                    return unknown();
                };
                if !known.is_empty() {
                    // The nearest placed save at or below this %, and at or above it.
                    let below = known
                        .iter()
                        .filter(|k| k.0 <= p)
                        .max_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                    let above = known
                        .iter()
                        .filter(|k| k.0 >= p)
                        .min_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
                    let one = |i: usize| (format!("≈ {}", self.chapters[i].name), i * 10 + 1);
                    let (group, order) = match (below, above) {
                        (Some(b), Some(a)) if b.1 == a.1 => one(b.1),
                        (Some(b), Some(a)) => {
                            let (lo, hi) = (b.1.min(a.1), b.1.max(a.1));
                            (
                                tr!(
                                    "chapters.to",
                                    a0 = num(lo),
                                    a1 = num(hi).trim_start_matches("Chapter ")
                                ),
                                lo * 10 + 5,
                            )
                        }
                        (Some(b), None) if b.1 < last => {
                            (tr!("chapters.or_later", a0 = num(b.1)), b.1 * 10 + 5)
                        }
                        (Some(b), None) => one(b.1),
                        (None, Some(a)) if a.1 == 0 => one(0),
                        (None, Some(a)) => {
                            (tr!("chapters.or_earlier", a0 = num(a.1)), a.1 * 10 - 5)
                        }
                        (None, None) => unreachable!("known isn't empty"),
                    };
                    return Placement {
                        group,
                        order: order as u32,
                        matched: false,
                    };
                }
                for (i, b) in self.bands.iter().enumerate() {
                    if p >= b.from && p < b.to {
                        return Placement {
                            group: format!("≈ {}", b.label),
                            order: 1000 + i as u32,
                            matched: false,
                        };
                    }
                }
                unknown()
            })
            .collect()
    }

    /// A user's chapters.json from an older list: the shipped list, plus the missions the user
    /// assigned that it doesn't have (kept in the chapter at the same position).
    pub fn upgrade(old: &Chapters, shipped: &Chapters) -> Chapters {
        let mut out = shipped.clone();
        for (i, c) in old.chapters.iter().enumerate() {
            let Some(target) = out.chapters.get(i).map(|c| c.name.clone()) else {
                continue;
            };
            for t in &c.titles {
                if let TitleRule::Exact(s) = t {
                    if out.chapter_of(s).is_none() {
                        out.assign(s, &target);
                    }
                }
            }
        }
        out.bands = old.bands.clone();
        out.autosave = old.autosave.clone();
        out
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
            c.optional
                .retain(|t| !matches!(t, TitleRule::Exact(s) if normalize(s) == m));
        }
        if let Some(c) = self.chapters.iter_mut().find(|c| c.name == chapter) {
            c.titles.push(TitleRule::Exact(mission.to_string()));
        }
    }
}

fn rule_hits(t: &TitleRule, mission: &str, m: &str) -> bool {
    match t {
        TitleRule::Exact(s) => normalize(s) == m,
        TitleRule::Regex { regex } => Regex::new(&format!("(?i){regex}"))
            .map(|r| r.is_match(mission))
            .unwrap_or(false),
    }
}

fn unknown() -> Placement {
    Placement {
        group: tr!("chapters.unknown").to_string(),
        order: u32::MAX,
        matched: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shipped() -> Chapters {
        serde_json::from_str(include_str!("../defaults/chapters.json")).unwrap()
    }

    #[test]
    fn shipped_list_places_missions() {
        let c = shipped();
        let ch1 = "Chapter 1: Just Like Paradise";
        assert_eq!(c.place("Just a Scratch", Some(3.96)).group, ch1);
        assert_eq!(c.place("Girls\u{2019} Trip", None).order, 10);
        assert_eq!(c.place("Don Gone", Some(19.8)).group, ch1);
        assert_eq!(
            c.place("photo shoot", None).group,
            "Chapter 4: Vice City, Baby"
        );
        assert_eq!(c.place("Hey Arnold", None).group, ch1);
        assert_eq!(c.place("Painkiller Supplier", None).order, 10);
        assert_eq!(
            c.place("Race Against Yago", None).group,
            "Chapter 3: Tits, Ass, Drug Money"
        );
        assert_eq!(c.place("That's Where the Money Is...", None).order, 30);
        assert_eq!(c.place("The End of the Road", None).order, 40);
        // Unlisted and alone: the bands.
        let p = c.place("Some Spoiler", Some(19.8));
        assert!(!p.matched);
        assert_eq!(p.group, "≈ 0-20 %");
        assert!(c.is_autosave("(Autosave) Don Gone", "SARC0015"));
        assert!(!c.is_autosave("Don Gone", "SARC0012"));
        let mut c = c;
        c.assign("Some Spoiler", "Chapter 2: Paradise Lost");
        assert!(c.place("some spoiler", None).matched);
    }

    #[test]
    fn unlisted_missions_placed_between_known_saves() {
        let c = shipped();
        let it = |m: &str, p: f64| (m.to_string(), Some(p));
        let items = vec![
            it("Gone Fishing", 2.0),
            it("Swamped", 15.0),
            it("Mystery A", 10.0), // between two chapter 1 saves
            it("Moses", 25.0),
            it("Mystery B", 20.0), // between chapter 1 and 2
            it("Mystery C", 40.0), // after the last known save (chapter 2)
            it("Mystery D", 1.0),  // before the first (chapter 1)
            ("Mystery E".to_string(), None),
        ];
        let g: Vec<String> = c.place_all(&items).into_iter().map(|p| p.group).collect();
        assert_eq!(g[2], "≈ Chapter 1: Just Like Paradise");
        assert_eq!(g[4], "≈ Chapter 1 to 2");
        assert_eq!(g[5], "≈ Chapter 2 or later");
        assert_eq!(g[6], "≈ Chapter 1: Just Like Paradise");
        assert_eq!(g[7], "Unknown");
    }

    #[test]
    fn an_assigned_mission_is_still_there_after_a_restart() {
        assert_eq!(shipped().version as u64, NEWEST);
        let t = tempfile::tempdir().unwrap();
        let root = crate::store::Root { exe_dir: t.path().into(), root: t.path().into(), portable: true };
        root.ensure_defaults().unwrap();
        let p = t.path().join("chapters.json");
        let mut c = Chapters::load(&p).unwrap();
        c.assign("My Own Mission", "Chapter 2: Paradise Lost");
        c.save(&p).unwrap();
        root.ensure_defaults().unwrap();
        assert_eq!(Chapters::load(&p).unwrap().chapter_of("my own mission"), Some(1));
        // One from the first version is brought up to date, with what was assigned.
        let mut old = shipped();
        old.version = 1;
        old.assign("Another", "Chapter 2: Paradise Lost");
        old.save(&p).unwrap();
        root.ensure_defaults().unwrap();
        let up = Chapters::load(&p).unwrap();
        assert_eq!((up.version, up.chapter_of("another")), (2, Some(1)));
        assert!(t.path().join("chapters.v1.json.bak").is_file());
    }

    #[test]
    fn upgrade_keeps_user_assignments() {
        let mut old = shipped();
        old.version = 1;
        old.assign("My Own Mission", "Chapter 2: Paradise Lost");
        old.chapters[1].name = "Old name".into();
        let up = Chapters::upgrade(&old, &shipped());
        assert_eq!(up.version, 2);
        assert_eq!(up.chapter_of("my own mission"), Some(1));
        assert_eq!(up.chapters[1].name, "Chapter 2: Paradise Lost");
    }
}
