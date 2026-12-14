//! Native mods: the `.dll` / `.asi` files a layer loads before the game starts.
//!
//! VODKA loads every `.dll` and `.asi` in `LARP_MODS_DIR` (when set), then in `mods\` beside
//! `vodka.exe`, skipping a name it already loaded. A player's own folder is passed as
//! `LARP_MODS_DIR`, so their mods come first and the install's still load. A file is turned off
//! by adding `.disabled` to its name; nothing is ever deleted (removed files go to `_to_delete`).
use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

pub const OFF: &str = ".disabled";

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ModFile {
    /// The name without `.disabled`.
    pub name: String,
    pub enabled: bool,
    pub bytes: u64,
    /// "dll", "asi", "addon" (a ReShade add-on, loaded by ReShade), "config" or "other".
    pub kind: String,
    /// The layer loads it itself (a .dll or .asi that is on).
    pub loaded_by_layer: bool,
}

fn kind_of(name: &str) -> &'static str {
    let l = name.to_ascii_lowercase();
    if l.ends_with(".dll") {
        "dll"
    } else if l.ends_with(".asi") {
        "asi"
    } else if l.ends_with(".addon64") || l.ends_with(".addon") {
        "addon"
    } else if l.ends_with(".ini")
        || l.ends_with(".json")
        || l.ends_with(".toml")
        || l.ends_with(".txt")
    {
        "config"
    } else {
        "other"
    }
}

const VISE_PROXY: &str = "xinput1_4.dll";

/// VISE beside the exe (`vise_core.dll` and its `xinput1_4.dll` proxy, parked as `.off` when
/// off, as VODKA's own launcher does): "on", "off", or "" when it isn't there.
pub fn vise_state(exe: &Path) -> String {
    let d = exe.parent().unwrap_or(Path::new("."));
    if !d.join("vise_core.dll").is_file() {
        return String::new();
    }
    if d.join(VISE_PROXY).is_file() {
        "on".into()
    } else if d.join(format!("{VISE_PROXY}.off")).is_file()
        || d.join(format!("{VISE_PROXY}.disabled")).is_file()
    {
        "off".into()
    } else {
        String::new()
    }
}

/// Turn VISE on or off by renaming its proxy (never deleting it).
pub fn set_vise(exe: &Path, on: bool) -> Result<()> {
    let d = exe.parent().unwrap_or(Path::new("."));
    let live = d.join(VISE_PROXY);
    let parked = [
        d.join(format!("{VISE_PROXY}.off")),
        d.join(format!("{VISE_PROXY}.disabled")),
    ];
    match (on, vise_state(exe).as_str()) {
        (_, "") => anyhow::bail!(tr!("mods.vise_isn_t_installed_beside", a0 = exe.display())),
        (true, "off") => {
            let from = parked.iter().find(|p| p.is_file()).unwrap();
            fs::rename(from, &live)?;
        }
        (false, "on") => fs::rename(&live, &parked[0])?,
        _ => {}
    }
    Ok(())
}

/// The install's own folder: `mods` beside the layer's exe.
pub fn install_dir(exe: &Path) -> PathBuf {
    exe.parent().unwrap_or(Path::new(".")).join("mods")
}

/// The files of a mods folder (not its subfolders, which the layer doesn't read), sorted.
pub fn list(dir: &Path) -> Vec<ModFile> {
    let Ok(rd) = fs::read_dir(dir) else {
        return vec![];
    };
    let mut v: Vec<ModFile> = rd
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .map(|e| {
            let full = e.file_name().to_string_lossy().to_string();
            let (name, enabled) = match full.strip_suffix(OFF) {
                Some(n) => (n.to_string(), false),
                None => (full.clone(), true),
            };
            let kind = kind_of(&name).to_string();
            ModFile {
                loaded_by_layer: enabled && (kind == "dll" || kind == "asi"),
                name,
                enabled,
                bytes: e.metadata().map(|m| m.len()).unwrap_or(0),
                kind,
            }
        })
        .collect();
    v.sort_by_key(|m| m.name.to_ascii_lowercase());
    v
}

fn checked_name(name: &str) -> Result<&str> {
    if name.is_empty() || name.contains(['/', '\\', ':']) || name == "." || name == ".." {
        bail!(tr!("mods.not_a_file_name", name = name));
    }
    Ok(name)
}

/// Turn a file on or off by renaming it.
pub fn set_enabled(dir: &Path, name: &str, on: bool) -> Result<()> {
    let name = checked_name(name)?;
    let (from, to) = (dir.join(format!("{name}{OFF}")), dir.join(name));
    let (from, to) = if on { (from, to) } else { (to, from) };
    if !from.is_file() {
        if to.is_file() {
            return Ok(());
        }
        bail!(tr!("mods.is_not_in", name = name, a0 = dir.display()));
    }
    if to.exists() {
        bail!(tr!(
            "mods.both_and_exist_remove_one_first",
            name = name,
            OFF = OFF
        ));
    }
    fs::rename(&from, &to).with_context(|| tr!("io.renaming", path = from.display()))
}

/// Copy files into the folder. A file with the same name and other content is moved to
/// `to_delete` first. Returns the names added.
pub fn add(dir: &Path, files: &[PathBuf], to_delete: &Path) -> Result<Vec<String>> {
    fs::create_dir_all(dir)?;
    let mut added = vec![];
    for src in files {
        let name = src
            .file_name()
            .context(tr!("mods.no_file_name"))?
            .to_string_lossy()
            .to_string();
        if !src.is_file() {
            bail!(tr!("mods.not_a_file", a0 = src.display()));
        }
        for existing in [dir.join(&name), dir.join(format!("{name}{OFF}"))] {
            if existing.is_file() {
                if fs::read(&existing)? == fs::read(src)?
                    && !existing.to_string_lossy().ends_with(OFF)
                {
                    continue;
                }
                park(&existing, to_delete)?;
            }
        }
        if !dir.join(&name).is_file() {
            fs::copy(src, dir.join(&name))
                .with_context(|| tr!("io.copying", path = src.display()))?;
        }
        added.push(name);
    }
    Ok(added)
}

/// Move a file to `to_delete\mods-<time>\`.
fn park(file: &Path, to_delete: &Path) -> Result<PathBuf> {
    let dest_dir = to_delete.join(format!("mods-{}", crate::util::now_stamp()));
    fs::create_dir_all(&dest_dir)?;
    let dest = dest_dir.join(file.file_name().context(tr!("mods.no_file_name"))?);
    if fs::rename(file, &dest).is_err() {
        fs::copy(file, &dest)?;
        fs::remove_file(file)?;
    }
    Ok(dest)
}

/// Remove a file from the folder (it goes to `to_delete`).
pub fn remove(dir: &Path, name: &str, to_delete: &Path) -> Result<PathBuf> {
    let name = checked_name(name)?;
    for p in [dir.join(name), dir.join(format!("{name}{OFF}"))] {
        if p.is_file() {
            return park(&p, to_delete);
        }
    }
    bail!(tr!("mods.is_not_in", name = name, a0 = dir.display()))
}

/// ReShade (and RenoDX add-ons): copy `ReShade64.dll` and any `.addon64` files into the folder.
/// The layer loads the DLL like any mod; ReShade then loads add-ons from its own folder.
/// Experimental: ReShade has to hook Direct3D 12 before the game creates its device.
pub fn add_reshade(
    dir: &Path,
    reshade_dll: &Path,
    addons: &[PathBuf],
    to_delete: &Path,
) -> Result<Vec<String>> {
    let name = reshade_dll
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if !name.starts_with("reshade") || !name.ends_with(".dll") {
        bail!(tr!("mods.pick_reshade64_dll_from_the_reshade"));
    }
    if let Some(bad) = addons.iter().find(|a| {
        !a.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("addon64"))
    }) {
        bail!(tr!("mods.not_a_64_bit_reshade_add", a0 = bad.display()));
    }
    let mut all = vec![reshade_dll.to_path_buf()];
    all.extend(addons.iter().cloned());
    let added = add(dir, &all, to_delete)?;
    // ReShade reads ReShade.ini beside itself: start one that keeps its files in this folder.
    let ini = dir.join("ReShade.ini");
    if !ini.exists() {
        fs::write(
            &ini,
            "[GENERAL]\r\nEffectSearchPaths=.\\reshade-shaders\\Shaders\\**\r\nTextureSearchPaths=.\\reshade-shaders\\Textures\\**\r\n",
        )?;
    }
    // Add-ons load early (before the game makes its device) and from this folder.
    crate::dlss5::ensure_ini(&ini)?;
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_enable_add_remove() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("mods");
        let bin = t.path().join("_to_delete");
        let src = t.path().join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("ViceHook.dll"), b"a").unwrap();
        fs::write(src.join("fov.asi"), b"b").unwrap();
        fs::write(src.join("fov.ini"), b"c").unwrap();
        assert!(list(&dir).is_empty());
        let added = add(
            &dir,
            &[
                src.join("ViceHook.dll"),
                src.join("fov.asi"),
                src.join("fov.ini"),
            ],
            &bin,
        )
        .unwrap();
        assert_eq!(added.len(), 3);
        let l = list(&dir);
        assert_eq!(
            l.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
            ["fov.asi", "fov.ini", "ViceHook.dll"]
        );
        assert!(l[0].loaded_by_layer && !l[1].loaded_by_layer);

        set_enabled(&dir, "fov.asi", false).unwrap();
        assert!(dir.join("fov.asi.disabled").is_file());
        let l = list(&dir);
        assert!(!l[0].enabled && !l[0].loaded_by_layer && l[0].name == "fov.asi");
        set_enabled(&dir, "fov.asi", false).unwrap(); // already off: nothing to do
        set_enabled(&dir, "missing.dll", true).unwrap_err();
        set_enabled(&dir, "fov.asi", true).unwrap();
        set_enabled(&dir, "fov.asi", true).unwrap();
        assert!(dir.join("fov.asi").is_file());

        // A new copy with other content parks the old one.
        fs::write(src.join("fov.asi"), b"new").unwrap();
        add(&dir, &[src.join("fov.asi")], &bin).unwrap();
        assert_eq!(fs::read(dir.join("fov.asi")).unwrap(), b"new");
        assert_eq!(fs::read_dir(&bin).unwrap().count(), 1);

        let parked = remove(&dir, "ViceHook.dll", &bin).unwrap();
        assert!(parked.is_file() && !dir.join("ViceHook.dll").exists());
        remove(&dir, "..", &bin).unwrap_err();
        remove(&dir, "missing.dll", &bin).unwrap_err();
    }

    #[test]
    fn vise_switch_renames_its_proxy() {
        let t = tempfile::tempdir().unwrap();
        let exe = t.path().join("vodka.exe");
        assert_eq!(vise_state(&exe), "");
        assert!(set_vise(&exe, false).is_err());
        fs::write(t.path().join("vise_core.dll"), b"v").unwrap();
        fs::write(t.path().join("xinput1_4.dll"), b"p").unwrap();
        assert_eq!(vise_state(&exe), "on");
        set_vise(&exe, false).unwrap();
        assert_eq!(vise_state(&exe), "off");
        assert!(t.path().join("xinput1_4.dll.off").is_file());
        set_vise(&exe, true).unwrap();
        assert_eq!(vise_state(&exe), "on");
    }

    #[test]
    fn reshade() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("mods");
        let bin = t.path().join("_to_delete");
        fs::write(t.path().join("ReShade64.dll"), b"r").unwrap();
        fs::write(t.path().join("renodx-gta6.addon64"), b"x").unwrap();
        fs::write(t.path().join("other.dll"), b"o").unwrap();
        add_reshade(&dir, &t.path().join("other.dll"), &[], &bin).unwrap_err();
        add_reshade(
            &dir,
            &t.path().join("ReShade64.dll"),
            &[t.path().join("other.dll")],
            &bin,
        )
        .unwrap_err();
        add_reshade(
            &dir,
            &t.path().join("ReShade64.dll"),
            &[t.path().join("renodx-gta6.addon64")],
            &bin,
        )
        .unwrap();
        let l = list(&dir);
        assert!(
            l.iter()
                .any(|m| m.name == "ReShade64.dll" && m.loaded_by_layer)
        );
        assert!(l.iter().any(|m| m.kind == "addon" && !m.loaded_by_layer));
        assert!(dir.join("ReShade.ini").is_file());
    }
}
