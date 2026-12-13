//! DLSS 5 (neural rendering) through ReShade and RenoDX's DLSS 5 add-on. Experimental.
//!
//! The layer loads `ReShade64.dll` from a mods folder like any mod; ReShade then loads the
//! RenoDX add-on (`.addon64`) from the same folder, early (`LoadFromDllMain=1`), and the add-on
//! uses NVIDIA's `nvngx_dlssnr.dll`, which goes beside the layer's exe (where the process
//! looks first, and not in the mods folder, which would load it as a mod). A `dlss5.json` in the
//! mods folder records the files so DLSS 5 can be turned on or off per player and removed.
//! Nothing is deleted: replaced or removed files go to `_to_delete`.
use crate::mods;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const MARKER: &str = "dlss5.json";
pub const MODEL: &str = "nvngx_dlssnr.dll";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Setup {
    /// File names in the mods folder.
    pub reshade: String,
    pub addon: String,
    /// The model's full path (beside the layer's exe).
    pub model: String,
    pub created: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub folder: String,
    pub reshade: String,
    pub addon: String,
    pub model: String,
    /// ReShade and the add-on are on (not `.disabled`).
    pub enabled: bool,
    /// Files the setup names that are gone.
    pub missing: Vec<String>,
}

fn check_name(p: &Path, ok: impl Fn(&str) -> bool, what: &str) -> Result<String> {
    let n = p
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if !p.is_file() || !ok(&n.to_ascii_lowercase()) {
        bail!("Pick {what} (got {}).", p.display());
    }
    Ok(n)
}

/// Make sure ReShade.ini loads add-ons early and from its own folder, keeping other settings.
pub fn ensure_ini(path: &Path) -> Result<()> {
    let text = fs::read_to_string(path).unwrap_or_default();
    let want = [("LoadFromDllMain", "1"), ("AddonPath", ".\\")];
    let mut out: Vec<String> = vec![];
    let mut in_addon = false;
    let mut seen_addon = false;
    let mut done = [false; 2];
    let flush = |out: &mut Vec<String>, done: &mut [bool; 2]| {
        for (i, (k, v)) in want.iter().enumerate() {
            if !done[i] {
                out.push(format!("{k}={v}"));
                done[i] = true;
            }
        }
    };
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            if in_addon {
                flush(&mut out, &mut done);
            }
            in_addon = t.eq_ignore_ascii_case("[ADDON]");
            seen_addon |= in_addon;
            out.push(line.to_string());
            continue;
        }
        if in_addon {
            if let Some((k, _)) = t.split_once('=') {
                if let Some(i) = want
                    .iter()
                    .position(|(w, _)| k.trim().eq_ignore_ascii_case(w))
                {
                    out.push(format!("{}={}", want[i].0, want[i].1));
                    done[i] = true;
                    continue;
                }
            }
        }
        out.push(line.to_string());
    }
    if in_addon {
        flush(&mut out, &mut done);
    }
    if !seen_addon {
        if !out.is_empty() {
            out.push(String::new());
        }
        out.push("[ADDON]".into());
        flush(&mut out, &mut done);
    }
    fs::write(path, out.join("\r\n") + "\r\n")?;
    Ok(())
}

/// Set DLSS 5 up in `mods_dir`, with the model beside the exe in `exe_dir`.
pub fn set_up(
    mods_dir: &Path,
    exe_dir: &Path,
    reshade: &Path,
    addon: &Path,
    model: &Path,
    to_delete: &Path,
) -> Result<Setup> {
    let rs = check_name(
        reshade,
        |n| n.starts_with("reshade") && n.ends_with(".dll"),
        "ReShade64.dll from a ReShade build with full add-on support",
    )?;
    let ad = check_name(
        addon,
        |n| n.ends_with(".addon64"),
        "RenoDX's DLSS 5 add-on (.addon64)",
    )?;
    check_name(model, |n| n == MODEL, "nvngx_dlssnr.dll (the DLSS 5 model)")?;
    mods::add(
        mods_dir,
        &[reshade.to_path_buf(), addon.to_path_buf()],
        to_delete,
    )?;
    // The model beside the exe; a different one there is moved to _to_delete first.
    let dest = exe_dir.join(MODEL);
    if dest.is_file() && fs::read(&dest)? != fs::read(model)? {
        let parked = to_delete.join(format!("dlss5-{}", crate::util::now_stamp()));
        fs::create_dir_all(&parked)?;
        fs::rename(&dest, parked.join(MODEL)).or_else(|_| {
            fs::copy(&dest, parked.join(MODEL)).and_then(|_| fs::remove_file(&dest))
        })?;
    }
    if !dest.is_file() {
        fs::copy(model, &dest).with_context(|| format!("copying {}", model.display()))?;
    }
    ensure_ini(&mods_dir.join("ReShade.ini"))?;
    let setup = Setup {
        reshade: rs,
        addon: ad,
        model: dest.display().to_string(),
        created: crate::util::now_iso(),
    };
    fs::write(mods_dir.join(MARKER), serde_json::to_string_pretty(&setup)?)?;
    Ok(setup)
}

pub fn load(mods_dir: &Path) -> Option<Setup> {
    serde_json::from_str(&fs::read_to_string(mods_dir.join(MARKER)).ok()?).ok()
}

/// DLSS 5 in this folder, if it was set up here.
pub fn status(mods_dir: &Path) -> Option<Status> {
    let s = load(mods_dir)?;
    let files = mods::list(mods_dir);
    let find = |n: &str| files.iter().find(|f| f.name.eq_ignore_ascii_case(n));
    let mut missing = vec![];
    for n in [&s.reshade, &s.addon] {
        if find(n).is_none() {
            missing.push(n.clone());
        }
    }
    if !Path::new(&s.model).is_file() {
        missing.push(s.model.clone());
    }
    Some(Status {
        folder: mods_dir.display().to_string(),
        enabled: find(&s.reshade).is_some_and(|f| f.enabled)
            && find(&s.addon).is_some_and(|f| f.enabled),
        reshade: s.reshade,
        addon: s.addon,
        model: s.model,
        missing,
    })
}

/// Turn DLSS 5 on or off: ReShade and the add-on get or lose `.disabled`.
pub fn set_enabled(mods_dir: &Path, on: bool) -> Result<()> {
    let s = load(mods_dir).context("DLSS 5 isn't set up in this folder.")?;
    for n in [&s.reshade, &s.addon] {
        mods::set_enabled(mods_dir, n, on)?;
    }
    Ok(())
}

/// Take DLSS 5 out of the folder: its files and the record go to `_to_delete`. The model beside
/// the exe is moved too unless another folder's setup still uses it (`keep_model`).
pub fn remove(mods_dir: &Path, to_delete: &Path, keep_model: bool) -> Result<Vec<PathBuf>> {
    let s = load(mods_dir).context("DLSS 5 isn't set up in this folder.")?;
    let mut moved = vec![];
    for n in [&s.reshade, &s.addon] {
        if let Ok(p) = mods::remove(mods_dir, n, to_delete) {
            moved.push(p);
        }
    }
    let parked = to_delete.join(format!("dlss5-{}", crate::util::now_stamp()));
    fs::create_dir_all(&parked)?;
    let model = PathBuf::from(&s.model);
    if !keep_model && model.is_file() {
        let d = parked.join(MODEL);
        fs::rename(&model, &d)
            .or_else(|_| fs::copy(&model, &d).and_then(|_| fs::remove_file(&model)))?;
        moved.push(d);
    }
    let d = parked.join(MARKER);
    fs::rename(mods_dir.join(MARKER), &d)?;
    moved.push(d);
    Ok(moved)
}

/// DLSS 5 runs on RTX 50 cards (older ones need a patched model).
pub fn is_rtx50(gpu_name: &str) -> bool {
    let u = gpu_name.to_ascii_uppercase();
    u.split(|c: char| !c.is_ascii_alphanumeric())
        .collect::<Vec<_>>()
        .windows(2)
        .any(|w| w[0] == "RTX" && w[1].len() == 4 && w[1].starts_with("50"))
        || u.contains("RTX50")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(t: &Path) -> (PathBuf, PathBuf, PathBuf) {
        let src = t.join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("ReShade64.dll"), b"rs").unwrap();
        fs::write(src.join("renodx-dlss5.addon64"), b"ad").unwrap();
        fs::write(src.join(MODEL), b"model").unwrap();
        (
            src.join("ReShade64.dll"),
            src.join("renodx-dlss5.addon64"),
            src.join(MODEL),
        )
    }

    #[test]
    fn set_up_toggle_remove() {
        let t = tempfile::tempdir().unwrap();
        let (rs, ad, model) = files(t.path());
        let exe = t.path().join("layer");
        let mods_dir = exe.join("mods");
        let bin = t.path().join("_to_delete");
        fs::create_dir_all(&exe).unwrap();
        assert!(status(&mods_dir).is_none());
        // Wrong files are refused.
        set_up(&mods_dir, &exe, &ad, &ad, &model, &bin).unwrap_err();
        set_up(&mods_dir, &exe, &rs, &rs, &model, &bin).unwrap_err();
        set_up(&mods_dir, &exe, &rs, &ad, &rs, &bin).unwrap_err();
        // An older model beside the exe is parked, not deleted.
        fs::write(exe.join(MODEL), b"old").unwrap();
        set_up(&mods_dir, &exe, &rs, &ad, &model, &bin).unwrap();
        assert_eq!(fs::read(exe.join(MODEL)).unwrap(), b"model");
        assert!(!mods_dir.join(MODEL).exists(), "the model is not a mod");
        let st = status(&mods_dir).unwrap();
        assert!(st.enabled && st.missing.is_empty());
        let ini = fs::read_to_string(mods_dir.join("ReShade.ini")).unwrap();
        assert!(ini.contains("LoadFromDllMain=1"));
        set_enabled(&mods_dir, false).unwrap();
        assert!(!status(&mods_dir).unwrap().enabled);
        assert!(mods_dir.join("ReShade64.dll.disabled").is_file());
        set_enabled(&mods_dir, true).unwrap();
        assert!(status(&mods_dir).unwrap().enabled);
        fs::remove_file(exe.join(MODEL)).unwrap();
        assert_eq!(status(&mods_dir).unwrap().missing.len(), 1);
        let moved = remove(&mods_dir, &bin, false).unwrap();
        assert_eq!(moved.len(), 3);
        assert!(status(&mods_dir).is_none());
        assert!(!mods_dir.join("ReShade64.dll").exists());
    }

    #[test]
    fn ini_keeps_other_settings() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("ReShade.ini");
        ensure_ini(&p).unwrap();
        assert_eq!(
            fs::read_to_string(&p).unwrap(),
            "[ADDON]\r\nLoadFromDllMain=1\r\nAddonPath=.\\\r\n"
        );
        fs::write(&p, "[GENERAL]\nNoReloadOnInit=0\n[ADDON]\nLoadFromDllMain=0\nDisabledAddons=x\n[INPUT]\nKeyOverlay=36,0,0,0\n").unwrap();
        ensure_ini(&p).unwrap();
        let s = fs::read_to_string(&p).unwrap();
        assert!(
            s.contains("NoReloadOnInit=0")
                && s.contains("DisabledAddons=x")
                && s.contains("KeyOverlay=36,0,0,0")
        );
        assert!(s.contains("LoadFromDllMain=1") && !s.contains("LoadFromDllMain=0"));
        let addon = s
            .split("[ADDON]")
            .nth(1)
            .unwrap()
            .split("[INPUT]")
            .next()
            .unwrap();
        assert!(addon.contains("AddonPath=.\\"));
    }

    #[test]
    fn rtx50() {
        assert!(is_rtx50("NVIDIA GeForce RTX 5070 Ti"));
        assert!(is_rtx50("NVIDIA GeForce RTX 5090"));
        assert!(!is_rtx50("NVIDIA GeForce RTX 4090"));
        assert!(!is_rtx50("AMD Radeon RX 9070 XT"));
    }
}
