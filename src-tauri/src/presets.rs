//! Built-in settings profiles to start from, and finding `settings.ini` files other installs
//! wrote, to make profiles from. Nothing here makes a profile by itself: the person picks.

use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    pub values: BTreeMap<String, String>,
    pub options: BTreeMap<String, String>,
}

fn map(kv: &[(&str, &str)]) -> BTreeMap<String, String> {
    kv.iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// The presets, in the order shown. The VODKA ones are what its launcher's one-click buttons
/// write ("Apply RTX preset", "Apply FSR 2x Setup").
pub fn all() -> Vec<Preset> {
    vec![
        Preset {
            id: "dlss5",
            name: tr!("presets.dlss_5"),
            about: tr!("presets.dlss_5_on_dlss_quality_with"),
            values: map(&[
                ("upscaler", "dlss"),
                ("upscaler_mode", "quality"),
                ("ray_reconstruction", "on"),
                ("frame_generation", "off"),
                ("reflex", "on"),
            ]),
            options: map(&[("dlss5", "on")]),
        },
        Preset {
            id: "rtx",
            name: tr!("presets.rtx_dlss_quality_frame_generation_2x"),
            about: tr!("presets.vodka_s_rtx_preset_dlss_quality"),
            values: map(&[
                ("upscaler", "dlss"),
                ("upscaler_mode", "quality"),
                ("frame_generation", "2x"),
                ("frame_generator", "dlss"),
                ("reflex", "on"),
            ]),
            options: map(&[("dlss5", "off")]),
        },
        Preset {
            id: "fsr",
            name: tr!("presets.fsr_quality_fsr_frame_generation_2x"),
            about: tr!("presets.vodka_s_setup_for_cards_without"),
            values: map(&[
                ("upscaler", "fsr"),
                ("upscaler_mode", "quality"),
                ("frame_generation", "2x"),
                ("frame_generator", "fsr"),
            ]),
            options: map(&[("dlss5", "off")]),
        },
        Preset {
            id: "steady30",
            name: tr!("presets.steady_30"),
            about: tr!("presets.a_30_fps_cap_with_dlss"),
            values: map(&[
                ("frame_rate", "30"),
                ("upscaler", "dlss"),
                ("upscaler_mode", "balanced"),
                ("frame_generation", "off"),
                ("reflex", "on"),
            ]),
            options: map(&[("dlss5", "off")]),
        },
        Preset {
            id: "cpu-light",
            name: tr!("presets.light_on_the_cpu"),
            about: tr!("presets.fewer_people_and_cars_and_a"),
            values: map(&[
                ("draw_scale", "70%"),
                ("crowd_density", "75%"),
                ("traffic_density", "75%"),
            ]),
            options: BTreeMap::new(),
        },
    ]
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub path: String,
    /// The folder above the game's id folder, e.g. `D:\Games\vodka-v0.6.0\portable\data`.
    pub folder: String,
    pub modified: u64,
    /// The values that aren't `default`.
    pub values: BTreeMap<String, String>,
}

const SKIP: &[&str] = &[
    "node_modules",
    "target",
    ".git",
    "_to_delete",
    "saves",
    "shaders",
    "dist",
    "src",
    "src-tauri",
];

fn walk(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if depth == 0 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_lowercase();
        if p.is_dir() {
            if !SKIP.contains(&name.as_str()) {
                walk(&p, depth - 1, out);
            }
        } else if name == "settings.ini" {
            out.push(p);
        }
    }
}

/// Every `settings.ini` under the given folders (six levels down at most), newest first.
pub fn find(bases: &[PathBuf]) -> Vec<Found> {
    let mut files = vec![];
    for b in bases {
        walk(b, 6, &mut files);
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut out: Vec<Found> = files
        .into_iter()
        .filter(|p| seen.insert(p.to_string_lossy().to_lowercase()))
        .filter_map(|p| {
            let text = crate::util::read_text(&p).ok()?;
            let values: BTreeMap<String, String> = crate::ini::read_values(&text)
                .into_iter()
                .filter(|(_, v)| v != "default")
                .collect();
            let modified = std::fs::metadata(&p)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let parent = p.parent()?;
            let folder = parent.parent().unwrap_or(parent);
            Some(Found {
                path: p.display().to_string(),
                folder: folder.display().to_string(),
                modified,
                values,
            })
        })
        .collect();
    out.sort_by(|a, b| b.modified.cmp(&a.modified));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_and_finding_settings_files() {
        let ids: Vec<_> = all().iter().map(|p| p.id).collect();
        assert_eq!(ids, ["dlss5", "rtx", "fsr", "steady30", "cpu-light"]);
        assert_eq!(all()[0].options["dlss5"], "on");
        let t = tempfile::tempdir().unwrap();
        let a = t
            .path()
            .join("vodka-v0.6.0")
            .join("portable")
            .join("data")
            .join("7952987A");
        let b = t.path().join("vodka-v0.6.0").join("node_modules").join("x");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(
            a.join("settings.ini"),
            "[picture]\r\nframe_rate = 30\r\nhdr = default\r\n",
        )
        .unwrap();
        std::fs::write(b.join("settings.ini"), "[picture]\r\nframe_rate = 60\r\n").unwrap();
        // The same folder twice is listed once; node_modules is not searched.
        let f = find(&[t.path().to_path_buf(), t.path().to_path_buf()]);
        assert_eq!(f.len(), 1);
        assert!(f[0].folder.ends_with("data"));
        assert_eq!(f[0].values.len(), 1);
        assert_eq!(f[0].values["frame_rate"], "30");
    }
}
