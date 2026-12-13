//! ReShade profiles: a named ReShade setup in its own folder, `reshade-profiles\<id>\`, that a
//! DLSS 5 run points ReShade at (`RESHADE_BASE_PATH_OVERRIDE`). It holds `ReShade.ini` (ReShade's
//! settings and the DLSS 5 add-on's tuning), presets, `Shaders\` and `Textures\`. ReShade's own
//! dll and the add-on stay in `dlss5\reshade\`; the DLSS 5 model stays in `dlss5\`.
//! `reshade-profiles\_shared\Shaders` and `Textures` are searched after a profile's own.
//! Nothing is deleted: a removed profile or a replaced file goes to `_to_delete`.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

use crate::dlss5::ini_set;

pub const SHARED: &str = "_shared";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Meta {
    pub version: u32,
    pub id: String,
    pub name: String,
    pub about: String,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    #[serde(flatten)]
    pub meta: Meta,
    pub dir: String,
    pub presets: Vec<String>,
    pub preset: String,
    pub shaders: usize,
    pub textures: usize,
    /// The DLSS 5 add-on's Strength (NRIntensity) and Style (NRStyle) as written, if set.
    pub strength: String,
    pub style: String,
    /// ReShade compiles only the effects the preset turns on (SkipLoadingDisabledEffects=1).
    pub fast_start: bool,
}

pub fn root_dir(root: &Path) -> PathBuf {
    root.join("reshade-profiles")
}

pub fn dir(root: &Path, id: &str) -> PathBuf {
    root_dir(root).join(id)
}

fn count_files(d: &Path) -> usize {
    let Ok(rd) = fs::read_dir(d) else { return 0 };
    rd.flatten()
        .map(|e| {
            let p = e.path();
            if p.is_dir() { count_files(&p) } else { 1 }
        })
        .sum()
}

fn ini_get(text: &str, section: &str, key: &str) -> Option<String> {
    let head = format!("[{section}]");
    let mut inside = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            inside = t.eq_ignore_ascii_case(&head);
            continue;
        }
        if inside {
            if let Some((k, v)) = t.split_once('=') {
                if k.trim().eq_ignore_ascii_case(key) {
                    return Some(v.trim().to_string());
                }
            }
        }
    }
    None
}

fn is_preset(p: &Path) -> bool {
    let n = p
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    n.ends_with(".ini") && n != "reshade.ini"
}

pub fn view(root: &Path, id: &str) -> Result<View> {
    let d = dir(root, id);
    let meta: Meta = serde_json::from_str(
        &fs::read_to_string(d.join("profile.json")).context("reading profile.json")?,
    )?;
    let ini = fs::read_to_string(d.join("ReShade.ini")).unwrap_or_default();
    let mut presets: Vec<String> = fs::read_dir(&d)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && is_preset(p))
                .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                .collect()
        })
        .unwrap_or_default();
    presets.sort();
    let preset = ini_get(&ini, "GENERAL", "PresetPath")
        .map(|p| p.trim_start_matches(".\\").to_string())
        .unwrap_or_default();
    Ok(View {
        dir: d.display().to_string(),
        presets,
        preset,
        shaders: count_files(&d.join("Shaders")),
        textures: count_files(&d.join("Textures")),
        strength: ini_get(&ini, "RenoDX.DLSS5", "NRIntensity").unwrap_or_default(),
        style: ini_get(&ini, "RenoDX.DLSS5", "NRStyle").unwrap_or_default(),
        fast_start: ini_get(&ini, "GENERAL", "SkipLoadingDisabledEffects").as_deref() == Some("1"),
        meta,
    })
}

pub fn list(root: &Path) -> Vec<View> {
    let mut v: Vec<View> = fs::read_dir(root_dir(root))
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().join("profile.json").is_file())
                .filter_map(|e| view(root, &e.file_name().to_string_lossy()).ok())
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| a.meta.name.to_lowercase().cmp(&b.meta.name.to_lowercase()));
    v
}

fn new_id(root: &Path, name: &str) -> String {
    let base = crate::util::slugify(name);
    let mut id = base.clone();
    let mut n = 2;
    while dir(root, &id).exists() || id == SHARED {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

/// A new profile, empty or copied from a ReShade setup folder (its ReShade.ini, presets, and the
/// shader and texture folders beside them). ReShade's dll and add-ons are not copied.
pub fn create(root: &Path, name: &str, about: &str, from: Option<&Path>) -> Result<View> {
    if name.trim().is_empty() {
        bail!("Give the ReShade profile a name.");
    }
    // A zip (one Export made, or a ReShade setup someone packed): unpacked first, and the folder
    // in it that holds ReShade.ini is the setup.
    let staged = match from {
        Some(z) if is_zip(z) => Some(unzip_staged(root, z)?),
        _ => None,
    };
    let found;
    let from = match &staged {
        Some(s) => {
            found = find_dir_with(s, "ReShade.ini", 3)
                .with_context(|| format!("No ReShade.ini in {}", from.unwrap().display()))?;
            Some(found.as_path())
        }
        None => from,
    };
    let id = new_id(root, name);
    let d = dir(root, &id);
    fs::create_dir_all(d.join("Shaders"))?;
    fs::create_dir_all(d.join("Textures"))?;
    fs::create_dir_all(root_dir(root).join(SHARED).join("Shaders"))?;
    fs::create_dir_all(root_dir(root).join(SHARED).join("Textures"))?;
    if let Some(src) = from {
        if !src.join("ReShade.ini").is_file() {
            bail!("No ReShade.ini in {}", src.display());
        }
        for e in fs::read_dir(src)?.flatten() {
            let p = e.path();
            if p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("ini")) {
                fs::copy(&p, d.join(e.file_name()))?;
            }
        }
        // The usual places shader packs put their files.
        for (sub, to) in [
            ("reshade-shaders\\Shaders", "Shaders"),
            ("reshade-shaders\\Textures", "Textures"),
            ("Shaders", "Shaders"),
            ("Textures", "Textures"),
        ] {
            let s = src.join(sub);
            if s.is_dir() {
                crate::util::copy_tree(&s, &d.join(to))?;
            }
        }
    }
    fs::write(
        d.join("profile.json"),
        serde_json::to_string_pretty(&Meta {
            version: 1,
            id: id.clone(),
            name: name.trim().into(),
            about: about.into(),
        })?,
    )?;
    if !d.join("ReShade.ini").is_file() {
        fs::write(d.join("ReShade.ini"), "")?;
    }
    // A shader pack can hold hundreds of effects; compiling them all at every start keeps the
    // game from its first DLSS frame long enough for the DLSS 5 add-on to warn about
    // Streamline. Only the preset's effects, unless the person turns this off.
    set_fast_start_in(&d, true)?;
    // An exported profile carries its own profile.json; the new one keeps this name and id.
    if let Some(s) = staged {
        crate::util::move_to_delete(root, &s)?;
    }
    view(root, &id)
}

fn is_zip(p: &Path) -> bool {
    p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("zip"))
}

fn find_dir_with(dir: &Path, file: &str, depth: u32) -> Option<PathBuf> {
    if dir.join(file).is_file() {
        return Some(dir.to_path_buf());
    }
    if depth == 0 {
        return None;
    }
    let mut subs: Vec<PathBuf> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    subs.sort();
    subs.into_iter()
        .find_map(|s| find_dir_with(&s, file, depth - 1))
}

fn find_named_dir(dir: &Path, name: &str, depth: u32) -> Option<PathBuf> {
    let mut subs: Vec<PathBuf> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    subs.sort();
    if let Some(s) = subs.iter().find(|s| {
        s.file_name()
            .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name))
    }) {
        return Some(s.clone());
    }
    if depth == 0 {
        return None;
    }
    subs.into_iter()
        .find_map(|s| find_named_dir(&s, name, depth - 1))
}

/// Unpack a zip into a fresh folder under `reshade-profiles\_staging`.
fn unzip_staged(root: &Path, zip_path: &Path) -> Result<PathBuf> {
    let to = root_dir(root)
        .join("_staging")
        .join(chrono::Local::now().format("%Y%m%d-%H%M%S%3f").to_string());
    fs::create_dir_all(&to)?;
    let mut z = zip::ZipArchive::new(fs::File::open(zip_path)?)?;
    for i in 0..z.len() {
        let mut e = z.by_index(i)?;
        let Some(rel) = e.enclosed_name() else {
            continue;
        };
        let out = to.join(rel);
        if e.is_dir() {
            fs::create_dir_all(&out)?;
        } else {
            if let Some(d) = out.parent() {
                fs::create_dir_all(d)?;
            }
            std::io::copy(&mut e, &mut fs::File::create(&out)?)?;
        }
    }
    Ok(to)
}

/// Zip a profile to `to` (a .zip path), for another PC or a backup.
pub fn export(root: &Path, id: &str, to: &Path) -> Result<()> {
    let d = dir(root, id);
    let tmp = crate::util::with_suffix(to, ".partial");
    {
        let mut z = zip::ZipWriter::new(fs::File::create(&tmp)?);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        crate::saves::add_dir(&mut z, &d, id, opts)?;
        z.finish()?;
    }
    fs::rename(&tmp, to)?;
    Ok(())
}

pub fn rename(root: &Path, id: &str, name: &str) -> Result<()> {
    let p = dir(root, id).join("profile.json");
    let mut m: Meta = serde_json::from_str(&fs::read_to_string(&p)?)?;
    m.name = name.trim().into();
    fs::write(p, serde_json::to_string_pretty(&m)?)?;
    Ok(())
}

pub fn remove(root: &Path, id: &str) -> Result<PathBuf> {
    if id == SHARED || id.is_empty() {
        bail!("That folder can't be removed here.");
    }
    crate::util::move_to_delete(root, &dir(root, id))
}

/// Copy files or folders into a profile's `Shaders`, `Textures` or the profile folder itself
/// (`preset`), or into the shared folders (`shared` true). A file already there goes to
/// `_to_delete` first.
pub fn add(root: &Path, id: &str, what: &str, files: &[PathBuf], shared: bool) -> Result<usize> {
    let base = if shared {
        root_dir(root).join(SHARED)
    } else {
        dir(root, id)
    };
    let to = match what {
        "shaders" => base.join("Shaders"),
        "textures" => base.join("Textures"),
        "preset" if !shared => base.clone(),
        _ => bail!("Unknown kind of file: {what}"),
    };
    fs::create_dir_all(&to)?;
    let mut n = 0;
    for f in files {
        if is_zip(f) && what != "preset" {
            // A shader pack: its Shaders and Textures folders go where they belong; a zip
            // without them is unpacked into the folder asked for.
            let s = unzip_staged(root, f)?;
            let sh = find_named_dir(&s, "Shaders", 3);
            let tx = find_named_dir(&s, "Textures", 3);
            if sh.is_none() && tx.is_none() {
                n += crate::util::copy_tree(&s, &to)? as usize;
            } else {
                if let Some(sh) = sh {
                    n += crate::util::copy_tree(&sh, &base.join("Shaders"))? as usize;
                }
                if let Some(tx) = tx {
                    n += crate::util::copy_tree(&tx, &base.join("Textures"))? as usize;
                }
            }
            crate::util::move_to_delete(root, &s)?;
            continue;
        }
        let name = f.file_name().context("no file name")?;
        let d = to.join(name);
        if d.exists() {
            crate::util::move_to_delete(root, &d)?;
        }
        if f.is_dir() {
            n += crate::util::copy_tree(f, &d)? as usize;
        } else {
            fs::copy(f, &d)?;
            n += 1;
        }
    }
    if what == "preset" {
        if let Some(first) = files.first().and_then(|f| f.file_name()) {
            set_preset(root, id, &first.to_string_lossy())?;
        }
    }
    Ok(n)
}

fn set_fast_start_in(d: &Path, on: bool) -> Result<()> {
    let p = d.join("ReShade.ini");
    let text = fs::read_to_string(&p).unwrap_or_default();
    let v = if on { "1" } else { "0" };
    let t = ini_set(&text, "GENERAL", "SkipLoadingDisabledEffects", Some(v));
    if t != text {
        fs::write(&p, t)?;
    }
    Ok(())
}

pub fn set_fast_start(root: &Path, id: &str, on: bool) -> Result<()> {
    set_fast_start_in(&dir(root, id), on)
}

pub fn set_preset(root: &Path, id: &str, file: &str) -> Result<()> {
    let p = dir(root, id).join("ReShade.ini");
    let text = fs::read_to_string(&p).unwrap_or_default();
    fs::write(
        &p,
        ini_set(&text, "GENERAL", "PresetPath", Some(&format!(".\\{file}"))),
    )?;
    Ok(())
}

/// Before a run: the lines this launcher keeps in the profile's ReShade.ini, and nothing else.
/// `addons` is where ReShade's add-on for DLSS 5 is; `model` the DLSS 5 model.
pub fn prepare(root: &Path, id: &str, addons: &Path, model: &Path) -> Result<PathBuf> {
    let d = dir(root, id);
    if !d.join("profile.json").is_file() {
        bail!("The ReShade profile \"{id}\" is gone. Pick another for this settings profile.");
    }
    let shared = root_dir(root).join(SHARED);
    let p = d.join("ReShade.ini");
    let mut t = fs::read_to_string(&p).unwrap_or_default();
    let old = t.clone();
    t = ini_set(&t, "ADDON", "LoadFromDllMain", None);
    t = ini_set(
        &t,
        "ADDON",
        "AddonPath",
        Some(&addons.display().to_string()),
    );
    let paths = |sub: &str| format!(".\\{sub}\\**,{}\\**", shared.join(sub).display());
    t = ini_set(&t, "GENERAL", "EffectSearchPaths", Some(&paths("Shaders")));
    t = ini_set(
        &t,
        "GENERAL",
        "TextureSearchPaths",
        Some(&paths("Textures")),
    );
    if ini_get(&t, "GENERAL", "PresetPath").is_none() {
        t = ini_set(&t, "GENERAL", "PresetPath", Some(".\\ReShadePreset.ini"));
    }
    t = ini_set(
        &t,
        "RenoDX.DLSS5",
        "NRRuntimePath",
        Some(&model.display().to_string()),
    );
    if t != old {
        fs::write(&p, t)?;
    }
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_add_prepare_remove() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("L");
        let src = t.path().join("game");
        fs::create_dir_all(src.join("reshade-shaders").join("Shaders")).unwrap();
        fs::write(
            src.join("reshade-shaders").join("Shaders").join("a.fx"),
            b"fx",
        )
        .unwrap();
        fs::write(src.join("ReShade.ini"), "[ADDON]\r\nLoadFromDllMain=1\r\n\r\n[RenoDX.DLSS5]\r\nNRIntensity=1.4\r\nNRStyle=1\r\n").unwrap();
        fs::write(src.join("Look.ini"), b"Techniques=a").unwrap();
        fs::write(src.join("ReShade64.dll"), b"dll").unwrap();
        let v = create(&root, "DLSS 5", "test", Some(&src)).unwrap();
        assert_eq!(v.meta.id, "dlss-5");
        assert_eq!(
            (v.shaders, v.strength.as_str(), v.style.as_str()),
            (1, "1.4", "1")
        );
        assert!(v.fast_start);
        set_fast_start(&root, "dlss-5", false).unwrap();
        assert!(!view(&root, "dlss-5").unwrap().fast_start);
        assert_eq!(v.presets, vec!["Look.ini".to_string()]);
        assert!(!dir(&root, "dlss-5").join("ReShade64.dll").exists());
        // A second one with the same name gets its own folder.
        assert_eq!(
            create(&root, "DLSS 5", "", None).unwrap().meta.id,
            "dlss-5-2"
        );
        // Adding a preset selects it; a file already there is parked, not lost.
        let np = t.path().join("Look.ini");
        fs::write(&np, b"Techniques=b").unwrap();
        add(&root, "dlss-5", "preset", &[np], false).unwrap();
        assert_eq!(view(&root, "dlss-5").unwrap().preset, "Look.ini");
        assert!(root.join("_to_delete").read_dir().unwrap().count() == 1);
        // Before a run: the add-on folder, search paths and the model; other settings stay.
        let d = prepare(
            &root,
            "dlss-5",
            Path::new("D:\\v\\dlss5\\reshade"),
            Path::new("D:\\v\\dlss5\\nvngx_dlssnr.dll"),
        )
        .unwrap();
        let ini = fs::read_to_string(d.join("ReShade.ini")).unwrap();
        assert!(!ini.contains("LoadFromDllMain"), "{ini}");
        assert!(ini.contains("AddonPath=D:\\v\\dlss5\\reshade"));
        assert!(ini.contains("EffectSearchPaths=.\\Shaders\\**,"));
        assert!(
            ini.contains("NRIntensity=1.4")
                && ini.contains("NRRuntimePath=D:\\v\\dlss5\\nvngx_dlssnr.dll")
        );
        assert!(ini.contains("PresetPath=.\\Look.ini"));
        assert_eq!(list(&root).len(), 2);
        remove(&root, "dlss-5-2").unwrap();
        assert_eq!(list(&root).len(), 1);
        assert!(remove(&root, SHARED).is_err());

        // Export and import again; a shader pack zip lands in the shared folders.
        let z = t.path().join("dlss-5.zip");
        export(&root, "dlss-5", &z).unwrap();
        let again = create(&root, "Copy", "", Some(&z)).unwrap();
        assert_eq!((again.shaders, again.preset.as_str()), (1, "Look.ini"));
        let pack = t.path().join("pack");
        fs::create_dir_all(pack.join("x").join("Shaders")).unwrap();
        fs::create_dir_all(pack.join("x").join("Textures")).unwrap();
        fs::write(pack.join("x").join("Shaders").join("b.fx"), b"fx").unwrap();
        fs::write(pack.join("x").join("Textures").join("t.png"), b"png").unwrap();
        let pz = t.path().join("pack.zip");
        {
            let mut w = zip::ZipWriter::new(fs::File::create(&pz).unwrap());
            crate::saves::add_dir(
                &mut w,
                &pack.join("x"),
                "x",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            w.finish().unwrap();
        }
        assert_eq!(add(&root, "copy", "shaders", &[pz], true).unwrap(), 2);
        assert!(
            root_dir(&root)
                .join(SHARED)
                .join("Textures")
                .join("t.png")
                .is_file()
        );
    }
}
