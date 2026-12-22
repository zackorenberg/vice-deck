//! DLSS 5 (neural rendering), experimental: ReShade with RenoDX's DLSS 5 add-on on the layer's
//! own DLSS calls.
//!
//! Everything DLSS 5 needs lives in its own folder beside the layer's exe, which
//! `Get-DLSS5.cmd` fills (or Tools → DLSS 5 from files you downloaded):
//!
//! ```text
//! dlss5\nvngx_dlss.dll, nvngx_dlssd.dll   NVIDIA DLSS / Ray Reconstruction
//! dlss5\nvngx_dlssnr.dll                  the DLSS 5 model (RTX 50 build or RTX 20-40 build)
//! dlss5\reshade\ReShade64.dll             ReShade with full add-on support
//! dlss5\reshade\renodx-dlss5.addon64      RenoDX's DLSS 5 add-on
//! dlss5\reshade\ReShade.ini               add-ons loaded early, from this folder
//! ```
//!
//! DLSS 5 is a launch option (`dlss5`: on/off, per install with a per-player override). Off
//! changes nothing. On points the layer's DLSS folder (`LARP_DLSS_PATH`) at `dlss5\` and has
//! the layer load ReShade from `dlss5\reshade\`: through its mods-folder variable where it has
//! one (VODKA), otherwise by copying ReShade and the add-on into the mods folder it reads, with a
//! record (`dlss5-reshade.json`) so later runs with DLSS 5 off turn those copies off again. The
//! normal `dlss\` and `streamline\` folders are never touched. Nothing is deleted: replaced or
//! removed files go to `_to_delete`.
use crate::kinds::ModsSupport;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const DIR: &str = "dlss5";
pub const MODEL: &str = "nvngx_dlssnr.dll";
pub const RESHADE: &str = "ReShade64.dll";
/// Record of ReShade files copied into a mods folder for DLSS 5.
pub const COPIES: &str = "dlss5-reshade.json";

/// Layers whose DLSS 5 folder was set on the layer form, by exe (lower case).
static DIRS: std::sync::Mutex<Vec<(String, PathBuf)>> = std::sync::Mutex::new(Vec::new());

fn key(exe: &Path) -> String {
    exe.display().to_string().replace('/', "\\").to_lowercase()
}

/// Sets the layers' own DLSS 5 folders (exe, folder), replacing the ones set before.
pub fn set_dirs(dirs: Vec<(PathBuf, PathBuf)>) {
    *DIRS.lock().unwrap() = dirs.into_iter().map(|(e, d)| (key(&e), d)).collect();
}

/// The layer's DLSS 5 folder: the one set on its form, else `dlss5\` beside its exe.
pub fn folder(exe: &Path) -> PathBuf {
    let k = key(exe);
    if let Some((_, d)) = DIRS.lock().unwrap().iter().find(|(e, _)| *e == k) {
        return d.clone();
    }
    exe.parent().unwrap_or(Path::new(".")).join(DIR)
}

/// The folder set on the layer's form, if any.
pub fn own_folder(exe: &Path) -> Option<PathBuf> {
    let k = key(exe);
    DIRS.lock()
        .unwrap()
        .iter()
        .find(|(e, _)| *e == k)
        .map(|(_, d)| d.clone())
}

pub fn reshade_dir(exe: &Path) -> PathBuf {
    folder(exe).join("reshade")
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FileState {
    pub name: String,
    pub path: String,
    pub present: bool,
    pub required: bool,
    pub about: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub folder: String,
    /// The folder exists at all.
    pub exists: bool,
    /// Every required file is there.
    pub ready: bool,
    pub files: Vec<FileState>,
    pub missing: Vec<String>,
    /// Which model is there: "RTX50", "RTX20-40", "other" or "" (none).
    pub model: String,
    pub model_label: String,
}

/// The add-on in `reshade\` (any `.addon64`; RenoDX's is `renodx-dlss5.addon64`).
fn addon(dir: &Path) -> Option<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.to_ascii_lowercase().ends_with(".addon64"))
        .collect();
    v.sort();
    v.into_iter().next()
}

/// The model builds the download script knows, told apart by size: (tier, label, size).
fn model_builds() -> Vec<(String, String, u64)> {
    crate::setup::runtimes()
        .components
        .into_iter()
        .filter(|c| c.variant_of.as_deref() == Some("DLSS5Model"))
        .filter_map(|c| {
            let size = c.files.iter().find(|f| f.name == MODEL)?.size?;
            Some((c.gpu.clone().unwrap_or_default(), c.label.clone(), size))
        })
        .collect()
}

pub fn status(exe: &Path) -> Status {
    let dir = folder(exe);
    let rs = reshade_dir(exe);
    let add = addon(&rs);
    let entries: [(PathBuf, &str, bool, &str); 5] = [
        (
            dir.join("nvngx_dlss.dll"),
            "nvngx_dlss.dll",
            true,
            tr!("dlss5.nvidia_dlss"),
        ),
        (
            dir.join("nvngx_dlssd.dll"),
            "nvngx_dlssd.dll",
            false,
            tr!("dlss5.ray_reconstruction_optional"),
        ),
        (dir.join(MODEL), MODEL, true, tr!("dlss5.the_dlss_5_model")),
        (
            rs.join(RESHADE),
            RESHADE,
            true,
            tr!("dlss5.reshade_with_full_add_on_support"),
        ),
        (
            rs.join(add.as_deref().unwrap_or("renodx-dlss5.addon64")),
            add.as_deref().unwrap_or("renodx-dlss5.addon64"),
            true,
            tr!("dlss5.renodx_s_dlss_5_add_on"),
        ),
    ];
    let files: Vec<FileState> = entries
        .iter()
        .map(|(p, n, req, about)| FileState {
            name: n.to_string(),
            path: p.display().to_string(),
            present: p.is_file(),
            required: *req,
            about: about.to_string(),
        })
        .collect();
    let missing: Vec<String> = files
        .iter()
        .filter(|f| f.required && !f.present)
        .map(|f| f.name.clone())
        .collect();
    let (model, model_label) = match fs::metadata(dir.join(MODEL)) {
        Ok(m) => model_builds()
            .into_iter()
            .find(|(_, _, size)| *size == m.len())
            .map(|(t, l, _)| (t, l))
            .unwrap_or((
                "other".into(),
                tr!("dlss5.a_dlss_5_model_the_download").to_string(),
            )),
        Err(_) => (String::new(), String::new()),
    };
    Status {
        folder: dir.display().to_string(),
        exists: dir.is_dir(),
        ready: missing.is_empty(),
        files,
        missing,
        model,
        model_label,
    }
}

/// The DLSS 5 model a card runs: "RTX50", "RTX20-40", or None for cards without DLSS 5.
pub fn gpu_tier(gpu_name: &str) -> Option<&'static str> {
    let u = gpu_name.to_ascii_uppercase();
    let words: Vec<&str> = u
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    for w in words.windows(2) {
        if w[0] == "RTX" && w[1].len() == 4 && w[1].chars().all(|c| c.is_ascii_digit()) {
            return match &w[1][..2] {
                "50" => Some("RTX50"),
                "20" | "30" | "40" => Some("RTX20-40"),
                _ => None,
            };
        }
    }
    None
}

/// `text` with `key` in `[section]` set to `value`, or taken out for None (case ignored).
pub fn ini_set(text: &str, section: &str, key: &str, value: Option<&str>) -> String {
    let head = format!("[{section}]");
    let mut out: Vec<String> = vec![];
    let (mut inside, mut seen, mut done) = (false, false, false);
    let put = |out: &mut Vec<String>, done: &mut bool| {
        if let (false, Some(v)) = (*done, value) {
            out.push(format!("{key}={v}"));
        }
        *done = true;
    };
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            if inside {
                // Before any blank lines that end the section.
                let mut tail = vec![];
                while out.last().is_some_and(|l| l.trim().is_empty()) {
                    tail.push(out.pop().unwrap());
                }
                put(&mut out, &mut done);
                out.extend(tail);
            }
            inside = t.eq_ignore_ascii_case(&head);
            seen |= inside;
            out.push(line.to_string());
            continue;
        }
        if inside
            && t.split_once('=')
                .is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(key))
        {
            put(&mut out, &mut done);
            continue;
        }
        out.push(line.to_string());
    }
    if inside {
        put(&mut out, &mut done);
    }
    if out.iter().all(|l| l.trim().is_empty()) {
        out.clear();
    }
    if !seen && value.is_some() {
        if out.last().is_some_and(|l| !l.trim().is_empty()) {
            out.push(String::new());
        }
        out.push(head);
        put(&mut out, &mut done);
    }
    if out.is_empty() {
        return String::new();
    }
    out.join("\r\n") + "\r\n"
}

/// Make sure ReShade.ini loads add-ons from its own folder and tells the DLSS 5 add-on where the
/// model is (`model`, when given), keeping other settings. A `LoadFromDllMain` key is taken out:
/// in ReShade 6.8 it names add-ons to load early, so `=1` made it look for a file called "1".
pub fn ensure_ini_for(path: &Path, model: Option<&Path>) -> Result<()> {
    let text = fs::read_to_string(path).unwrap_or_default();
    let mut new = ini_set(&text, "ADDON", "LoadFromDllMain", None);
    new = ini_set(&new, "ADDON", "AddonPath", Some(".\\"));
    if let Some(m) = model {
        new = ini_set(
            &new,
            "RenoDX.DLSS5",
            "NRRuntimePath",
            Some(&m.display().to_string()),
        );
    }
    if new != text {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p)?;
        }
        fs::write(path, new)?;
    }
    Ok(())
}

pub fn ensure_ini(path: &Path) -> Result<()> {
    ensure_ini_for(path, None)
}

fn park(file: &Path, to_delete: &Path) -> Result<PathBuf> {
    let dir = to_delete.join(format!("dlss5-{}", crate::util::now_stamp()));
    fs::create_dir_all(&dir)?;
    let mut d = dir.join(file.file_name().unwrap_or_default());
    let mut n = 1;
    while d.exists() {
        d = dir.join(format!(
            "{}.{n}",
            file.file_name().unwrap_or_default().to_string_lossy()
        ));
        n += 1;
    }
    crate::util::move_path(file, &d)?;
    Ok(d)
}

/// Put `src` at `dest`; a different file already there goes to `_to_delete` first.
fn place(src: &Path, dest: &Path, to_delete: &Path) -> Result<bool> {
    if dest.is_file() {
        if fs::read(dest)? == fs::read(src)? {
            return Ok(false);
        }
        park(dest, to_delete)?;
    }
    if let Some(p) = dest.parent() {
        fs::create_dir_all(p)?;
    }
    fs::copy(src, dest).with_context(|| tr!("io.copying", path = src.display()))?;
    Ok(true)
}

/// Where a downloaded file goes in the DLSS 5 folder, by its name.
fn slot(exe: &Path, name: &str) -> Option<PathBuf> {
    let l = name.to_ascii_lowercase();
    match l.as_str() {
        "nvngx_dlss.dll" | "nvngx_dlssd.dll" | MODEL_LC => Some(folder(exe).join(name)),
        "reshade64.dll" => Some(reshade_dir(exe).join(RESHADE)),
        _ if l.ends_with(".addon64") => Some(reshade_dir(exe).join(name)),
        _ => None,
    }
}
const MODEL_LC: &str = "nvngx_dlssnr.dll";

/// Put files you downloaded where they go, by name. Returns what was placed.
pub fn add_files(exe: &Path, files: &[PathBuf], to_delete: &Path) -> Result<Vec<String>> {
    let mut plan = vec![];
    for f in files {
        let name = f
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let Some(dest) = slot(exe, &name) else {
            bail!(tr!("dlss5.isn_t_a_dlss_5_file", name = name));
        };
        if !f.is_file() {
            bail!(tr!("dlss5.isn_t_there", a0 = f.display()));
        }
        plan.push((f.clone(), dest));
    }
    let mut done = vec![];
    for (src, dest) in plan {
        place(&src, &dest, to_delete)?;
        done.push(dest.display().to_string());
    }
    ensure_ini(&reshade_dir(exe).join("ReShade.ini"))?;
    Ok(done)
}

/// Copy NVIDIA DLSS from the install's normal DLSS folder when the DLSS 5 folder has none.
pub fn copy_dlss(exe: &Path, from: &Path) -> Result<Vec<String>> {
    let mut done = vec![];
    for n in ["nvngx_dlss.dll", "nvngx_dlssd.dll"] {
        let (s, d) = (from.join(n), folder(exe).join(n));
        if s.is_file() && !d.is_file() {
            fs::create_dir_all(folder(exe))?;
            fs::copy(&s, &d)?;
            done.push(n.to_string());
        }
    }
    Ok(done)
}

/// Move the whole DLSS 5 folder to `_to_delete`.
pub fn remove(exe: &Path, to_delete: &Path) -> Result<PathBuf> {
    let dir = folder(exe);
    if !dir.is_dir() {
        bail!(tr!("dlss5.there_s_no_dlss_5_folder", a0 = dir.display()));
    }
    let dest = to_delete
        .join(format!("dlss5-{}", crate::util::now_stamp()))
        .join(DIR);
    fs::create_dir_all(dest.parent().unwrap())?;
    crate::util::move_path(&dir, &dest)
        .with_context(|| tr!("dlss5.moving_is_the_game_running", a0 = dir.display()))?;
    Ok(dest)
}

/// What a run with DLSS 5 on needs: environment, and a mods folder to copy ReShade into when
/// the layer can't be pointed at `dlss5\reshade` (it has no mods-folder variable, or the
/// player's own mods folder already takes it).
#[derive(Debug, PartialEq)]
pub struct Plan {
    pub env: Vec<(String, String)>,
    pub copy_to: Option<PathBuf>,
}

/// `look`, and ReShade.ini made ready for it.
pub fn plan(
    exe: &Path,
    dlss_env: &str,
    mods: Option<&ModsSupport>,
    player_mods: &str,
    player_mods_dir: &Path,
) -> Result<Plan> {
    let p = look(exe, dlss_env, mods, player_mods, player_mods_dir)?;
    ensure_ini_for(
        &reshade_dir(exe).join("ReShade.ini"),
        Some(&folder(exe).join(MODEL)),
    )?;
    Ok(p)
}

/// What the plan would be, writing nothing.
pub fn look(
    exe: &Path,
    dlss_env: &str,
    mods: Option<&ModsSupport>,
    player_mods: &str,
    player_mods_dir: &Path,
) -> Result<Plan> {
    let st = status(exe);
    if !st.ready {
        bail!(tr!(
            "dlss5.dlss_5_is_on_but_is",
            folder = st.folder,
            missing = st.missing.join(", ")
        ));
    }
    let Some(mods) = mods else {
        bail!(tr!("dlss5.dlss_5_loads_through_reshade_as"));
    };
    if player_mods == "off" {
        bail!(tr!("dlss5.dlss_5_loads_through_reshade_which"));
    }
    let mut env = vec![
        (
            dlss_env.to_string(),
            folder(exe).display().to_string(),
        ),
        // ReShade refuses to start (DllMain fails, Windows error 1114) when it is loaded under its
        // own name by anything but its injector; this tells it the load is intended.
        ("RESHADE_DISABLE_LOADING_CHECK".to_string(), "1".to_string()),
    ];
    let copy_to = match (&mods.dir_env, player_mods) {
        (Some(var), m) if m != "player" => {
            env.push((var.clone(), reshade_dir(exe).display().to_string()));
            None
        }
        (_, "player") => Some(player_mods_dir.to_path_buf()),
        _ => Some(crate::mods::install_dir(exe)),
    };
    // Injected, ReShade takes its ReShade.ini, log and add-ons from the exe's folder; this
    // points it at the folder it was loaded from, where the add-on and its ReShade.ini are.
    let base = copy_to.clone().unwrap_or_else(|| reshade_dir(exe));
    env.push((
        "RESHADE_BASE_PATH_OVERRIDE".to_string(),
        base.display().to_string(),
    ));
    Ok(Plan { env, copy_to })
}

#[derive(Default, Serialize, Deserialize)]
struct Copies {
    files: Vec<String>,
}

fn read_copies(dir: &Path) -> Option<Copies> {
    serde_json::from_str(&fs::read_to_string(dir.join(COPIES)).ok()?).ok()
}

/// Keep ReShade copies in step with the run: copied (and on) in `target`, turned off
/// (`.disabled`) in every other folder of `folders` that has DLSS 5 copies.
pub fn sync_copies(
    exe: &Path,
    target: Option<&Path>,
    folders: &[PathBuf],
    to_delete: &Path,
) -> Result<()> {
    for dir in folders {
        if Some(dir.as_path()) == target {
            continue;
        }
        if let Some(c) = read_copies(dir) {
            for n in c
                .files
                .iter()
                .filter(|n| !n.eq_ignore_ascii_case("ReShade.ini"))
            {
                let p = dir.join(n);
                if p.is_file() {
                    fs::rename(&p, dir.join(format!("{n}.disabled")))?;
                }
            }
        }
    }
    let Some(dir) = target else { return Ok(()) };
    let rs = reshade_dir(exe);
    let add = addon(&rs).context(tr!("dlss5.the_dlss_5_add_on_is"))?;
    let mine = read_copies(dir).unwrap_or_default();
    fs::create_dir_all(dir)?;
    let mut files = vec![];
    for n in [RESHADE.to_string(), add] {
        let dest = dir.join(&n);
        let off = dir.join(format!("{n}.disabled"));
        let ours = mine.files.iter().any(|m| m.eq_ignore_ascii_case(&n));
        if !dest.exists() && off.is_file() && ours {
            fs::rename(&off, &dest)?;
        }
        if dest.is_file() && !ours && fs::read(&dest)? != fs::read(rs.join(&n))? {
            // Someone else's ReShade: keep it in _to_delete rather than overwrite it.
            park(&dest, to_delete)?;
        }
        if !dest.is_file() || fs::read(&dest)? != fs::read(rs.join(&n))? {
            fs::copy(rs.join(&n), &dest)?;
        }
        files.push(n);
    }
    let ini = dir.join("ReShade.ini");
    if !ini.is_file() {
        if rs.join("ReShade.ini").is_file() {
            fs::copy(rs.join("ReShade.ini"), &ini)?;
        }
        files.push("ReShade.ini".into());
    } else if mine.files.iter().any(|m| m == "ReShade.ini") {
        files.push("ReShade.ini".into());
    }
    ensure_ini_for(&ini, Some(&folder(exe).join(MODEL)))?;
    fs::write(
        dir.join(COPIES),
        serde_json::to_string_pretty(&Copies { files })?,
    )?;
    Ok(())
}

/// ReShade.ini and ReShade.log beside the game's exe, left by DLSS 5 runs from before ReShade
/// was pointed at its own folder (0.10.2 and older): ReShade wrote them there, and no ReShade
/// reads them now. Moved to `_to_delete` (under `root`), unless a ReShade of the person's own
/// sits beside the exe (a proxy dll), whose files they are.
pub fn park_stray_ini(exe: &Path, root: &Path) -> Result<Vec<PathBuf>> {
    let dir = exe.parent().unwrap_or(Path::new("."));
    let own = [
        "ReShade64.dll",
        "dxgi.dll",
        "d3d11.dll",
        "d3d12.dll",
        "dinput8.dll",
        "opengl32.dll",
    ]
    .iter()
    .any(|d| dir.join(d).is_file());
    let mut moved = vec![];
    if own {
        return Ok(moved);
    }
    for n in ["ReShade.ini", "ReShade.log"] {
        let p = dir.join(n);
        if p.is_file() {
            moved.push(crate::util::move_to_delete(root, &p)?);
        }
    }
    Ok(moved)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(t: &Path) -> PathBuf {
        let exe = t.join("vodka").join("vodka.exe");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, b"exe").unwrap();
        exe
    }

    fn downloads(t: &Path) -> Vec<PathBuf> {
        let d = t.join("dl");
        fs::create_dir_all(&d).unwrap();
        [
            "nvngx_dlss.dll",
            "nvngx_dlssnr.dll",
            "ReShade64.dll",
            "renodx-dlss5.addon64",
        ]
        .iter()
        .map(|n| {
            fs::write(d.join(n), n.as_bytes()).unwrap();
            d.join(n)
        })
        .collect()
    }

    fn vodka_mods() -> ModsSupport {
        ModsSupport {
            dir_env: Some("LARP_MODS_DIR".into()),
            off_env: Some("LARP_NO_MODS".into()),
            ..Default::default()
        }
    }

    #[test]
    fn files_go_in_their_own_folder() {
        let t = tempfile::tempdir().unwrap();
        let exe = layer(t.path());
        let bin = t.path().join("_to_delete");
        assert!(!status(&exe).exists);
        add_files(&exe, &[t.path().join("x.dll")], &bin).unwrap_err();
        let dl = downloads(t.path());
        // A normal DLSS folder is never touched.
        let normal = exe.parent().unwrap().join("dlss");
        fs::create_dir_all(&normal).unwrap();
        fs::write(normal.join("nvngx_dlss.dll"), b"normal").unwrap();
        add_files(&exe, &dl, &bin).unwrap();
        let st = status(&exe);
        assert!(st.ready, "{st:?}");
        assert_eq!(st.model, "other");
        assert_eq!(fs::read(normal.join("nvngx_dlss.dll")).unwrap(), b"normal");
        assert!(folder(&exe).join(MODEL).is_file());
        assert!(reshade_dir(&exe).join("renodx-dlss5.addon64").is_file());
        assert!(
            fs::read_to_string(reshade_dir(&exe).join("ReShade.ini"))
                .unwrap()
                .contains("AddonPath=.\\")
        );
        // A different model is parked, not deleted.
        fs::write(t.path().join("dl").join(MODEL), b"newer").unwrap();
        add_files(&exe, &[t.path().join("dl").join(MODEL)], &bin).unwrap();
        assert_eq!(fs::read(folder(&exe).join(MODEL)).unwrap(), b"newer");
        assert!(fs::read_dir(&bin).unwrap().count() == 1);
        let moved = remove(&exe, &bin).unwrap();
        assert!(moved.join(MODEL).is_file() && !folder(&exe).exists());
    }

    #[test]
    fn copy_dlss_fills_only_whats_missing() {
        let t = tempfile::tempdir().unwrap();
        let exe = layer(t.path());
        let normal = t.path().join("dlss");
        fs::create_dir_all(&normal).unwrap();
        fs::write(normal.join("nvngx_dlss.dll"), b"d").unwrap();
        assert_eq!(copy_dlss(&exe, &normal).unwrap(), vec!["nvngx_dlss.dll"]);
        assert!(copy_dlss(&exe, &normal).unwrap().is_empty());
    }

    #[test]
    fn plan_points_vodka_at_the_dlss5_folder() {
        let t = tempfile::tempdir().unwrap();
        let exe = layer(t.path());
        let pm = t.path().join("player-mods");
        let err = plan(&exe, "LARP_DLSS_PATH", Some(&vodka_mods()), "", &pm)
            .unwrap_err()
            .to_string();
        assert!(err.contains("Get-DLSS5.cmd"), "{err}");
        add_files(&exe, &downloads(t.path()), &t.path().join("bin")).unwrap();
        let p = plan(&exe, "LARP_DLSS_PATH", Some(&vodka_mods()), "", &pm).unwrap();
        assert_eq!(p.copy_to, None);
        assert_eq!(
            p.env,
            vec![
                ("LARP_DLSS_PATH".into(), folder(&exe).display().to_string()),
                ("RESHADE_DISABLE_LOADING_CHECK".into(), "1".into()),
                (
                    "LARP_MODS_DIR".into(),
                    reshade_dir(&exe).display().to_string()
                ),
                (
                    "RESHADE_BASE_PATH_OVERRIDE".into(),
                    reshade_dir(&exe).display().to_string()
                ),
            ]
        );
        // The player's own mods folder already takes LARP_MODS_DIR: ReShade is copied there.
        assert_eq!(
            plan(&exe, "LARP_DLSS_PATH", Some(&vodka_mods()), "player", &pm)
                .unwrap()
                .copy_to,
            Some(pm.clone())
        );
        // larp has no mods-folder variable: its mods folder beside the exe.
        let larp = ModsSupport {
            dir_env: None,
            off_env: Some("LARP_NO_MODS".into()),
            ..Default::default()
        };
        assert_eq!(
            plan(&exe, "LARP_DLSS_PATH", Some(&larp), "", &pm).unwrap().copy_to,
            Some(crate::mods::install_dir(&exe))
        );
        assert!(plan(&exe, "LARP_DLSS_PATH", Some(&vodka_mods()), "off", &pm).is_err());
        assert!(plan(&exe, "LARP_DLSS_PATH", None, "", &pm).is_err());
    }

    #[test]
    fn copies_follow_the_switch_and_spare_other_reshades() {
        let t = tempfile::tempdir().unwrap();
        let exe = layer(t.path());
        let bin = t.path().join("bin");
        add_files(&exe, &downloads(t.path()), &bin).unwrap();
        let mods = crate::mods::install_dir(&exe);
        fs::create_dir_all(&mods).unwrap();
        fs::write(mods.join(RESHADE), b"someone else's").unwrap();
        fs::write(mods.join("other.dll"), b"o").unwrap();
        let folders = vec![mods.clone(), t.path().join("player-mods")];
        sync_copies(&exe, Some(&mods), &folders, &bin).unwrap();
        assert_eq!(fs::read(mods.join(RESHADE)).unwrap(), b"ReShade64.dll");
        assert!(mods.join("renodx-dlss5.addon64").is_file() && mods.join(COPIES).is_file());
        assert!(
            fs::read_dir(&bin).unwrap().count() >= 1,
            "the other ReShade was parked"
        );
        // Off: our copies are turned off, other mods are left.
        sync_copies(&exe, None, &folders, &bin).unwrap();
        assert!(mods.join("ReShade64.dll.disabled").is_file() && !mods.join(RESHADE).exists());
        assert!(mods.join("other.dll").is_file());
        // On again: back on.
        sync_copies(&exe, Some(&mods), &folders, &bin).unwrap();
        assert!(mods.join(RESHADE).is_file() && !mods.join("ReShade64.dll.disabled").exists());
    }

    #[test]
    fn ini_keeps_other_settings() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("ReShade.ini");
        ensure_ini(&p).unwrap();
        assert_eq!(
            fs::read_to_string(&p).unwrap(),
            "[ADDON]\r\nAddonPath=.\\\r\n"
        );
        fs::write(&p, "[GENERAL]\nNoReloadOnInit=0\n[ADDON]\nLoadFromDllMain=0\nDisabledAddons=x\n[INPUT]\nKeyOverlay=36,0,0,0\n").unwrap();
        ensure_ini(&p).unwrap();
        let s = fs::read_to_string(&p).unwrap();
        assert!(
            s.contains("NoReloadOnInit=0")
                && s.contains("DisabledAddons=x")
                && s.contains("KeyOverlay=36,0,0,0")
        );
        assert!(!s.contains("LoadFromDllMain"));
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
    fn ini_tells_the_addon_where_the_model_is() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("ReShade.ini");
        fs::write(&p, "[ADDON]\r\nLoadFromDllMain=1\r\nAddonPath=.\\\r\n\r\n[RenoDX.DLSS5]\r\nNRIntensity=1.2\r\n").unwrap();
        ensure_ini_for(&p, Some(Path::new(r"D:\v\dlss5\nvngx_dlssnr.dll"))).unwrap();
        let s = fs::read_to_string(&p).unwrap();
        assert_eq!(
            s,
            "[ADDON]\r\nAddonPath=.\\\r\n\r\n[RenoDX.DLSS5]\r\nNRIntensity=1.2\r\nNRRuntimePath=D:\\v\\dlss5\\nvngx_dlssnr.dll\r\n"
        );
        // Again: nothing changes.
        ensure_ini_for(&p, Some(Path::new(r"D:\v\dlss5\nvngx_dlssnr.dll"))).unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), s);
    }

    #[test]
    fn tiers() {
        assert_eq!(gpu_tier("NVIDIA GeForce RTX 5070 Ti"), Some("RTX50"));
        assert_eq!(gpu_tier("NVIDIA GeForce RTX 4090"), Some("RTX20-40"));
        assert_eq!(gpu_tier("NVIDIA GeForce RTX 2060 SUPER"), Some("RTX20-40"));
        assert_eq!(gpu_tier("NVIDIA GeForce GTX 1080"), None);
        assert_eq!(gpu_tier("AMD Radeon RX 9070 XT"), None);
    }

    #[test]
    fn the_shipped_model_builds_are_known() {
        let b = model_builds();
        assert!(b.iter().any(|(t, _, s)| t == "RTX50" && *s == 266_424_944));
        assert!(
            b.iter()
                .any(|(t, _, s)| t == "RTX20-40" && *s == 165_830_144)
        );
    }

    #[test]
    fn stray_ini_beside_the_exe_is_parked_unless_a_reshade_of_its_own_is_there() {
        let t = tempfile::tempdir().unwrap();
        let exe = t.path().join("vodka.exe");
        std::fs::write(t.path().join("ReShade.ini"), "[GENERAL]").unwrap();
        std::fs::write(t.path().join("ReShade.log"), "x").unwrap();
        std::fs::write(t.path().join("dxgi.dll"), "x").unwrap();
        assert!(park_stray_ini(&exe, t.path()).unwrap().is_empty());
        std::fs::remove_file(t.path().join("dxgi.dll")).unwrap();
        assert_eq!(park_stray_ini(&exe, t.path()).unwrap().len(), 2);
        assert!(!t.path().join("ReShade.ini").exists());
        assert_eq!(
            std::fs::read_dir(t.path().join("_to_delete"))
                .unwrap()
                .count(),
            2
        );
    }
}
