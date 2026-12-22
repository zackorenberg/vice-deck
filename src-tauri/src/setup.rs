//! PC checks (the usual causes of crashes and low frame rates) and the install file check.
//!
//! Every check can run on its own. The ones whose test or fix needs administrator rights are
//! marked `admin`: they are off before Play unless turned on in the launcher options, and are
//! offered when an install is added. Fixes change only what their button says; files are never
//! deleted (they go to `_to_delete`).
use crate::kinds::Kind;
use crate::store::{Install, Root};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Ok,
    Warn,
    Bad,
    Info,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub id: String,
    pub title: String,
    pub status: Status,
    pub detail: String,
    /// Label of the button that fixes it, when the launcher can.
    pub fix: Option<String>,
    /// The check or its fix needs administrator rights (one Windows prompt).
    pub admin: bool,
    /// The fix takes effect after Windows restarts.
    pub reboot: bool,
}

impl Check {
    fn new(id: &str, title: &str, status: Status, detail: impl Into<String>) -> Check {
        Check {
            id: id.into(),
            title: title.into(),
            status,
            detail: detail.into(),
            fix: None,
            admin: checks().into_iter().any(|c| c.id == id && c.admin),
            reboot: false,
        }
    }
    fn fix(mut self, label: &str, reboot: bool) -> Check {
        if self.status != Status::Ok {
            self.fix = Some(label.into());
            self.reboot = reboot;
        }
        self
    }
}

/// The checks, in the order they show.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckInfo {
    pub id: &'static str,
    pub title: &'static str,
    pub about: &'static str,
    pub admin: bool,
}

pub fn checks() -> Vec<CheckInfo> {
    vec![
        CheckInfo {
            id: "gpu",
            title: tr!("setup.graphics_card"),
            about: tr!("setup.which_card_the_game_will_use"),
            admin: false,
        },
        CheckInfo {
            id: "driver",
            title: tr!("setup.nvidia_driver"),
            about: tr!("setup.older_drivers_reset_more_and_lack"),
            admin: false,
        },
        CheckInfo {
            id: "pagefile",
            title: tr!("setup.windows_pagefile"),
            about: tr!("setup.too_small_or_off_crashes_with"),
            admin: true,
        },
        CheckInfo {
            id: "nvprofile",
            title: tr!("setup.nvidia_shader_cache_profile"),
            about: tr!("setup.the_driver_s_512_mb_default"),
            admin: true,
        },
        CheckInfo {
            id: "gpupref",
            title: tr!("setup.gpu_used_by_the_layer"),
            about: tr!("setup.on_pcs_with_two_gpus_windows"),
            admin: false,
        },
        CheckInfo {
            id: "hags",
            title: tr!("setup.hardware_accelerated_gpu_scheduling"),
            about: tr!("setup.needed_for_dlss_frame_generation_the"),
            admin: true,
        },
        CheckInfo {
            id: "gamefiles",
            title: tr!("setup.game_files"),
            about: tr!("setup.the_files_the_game_checks_at"),
            admin: false,
        },
        CheckInfo {
            id: "shaders",
            title: tr!("setup.shader_replacements"),
            about: tr!("setup.a_shader_replace_folder_from_another"),
            admin: false,
        },
        CheckInfo {
            id: "remappers",
            title: tr!("setup.controller_remappers"),
            about: tr!("setup.ds4windows_rewasd_and_others_can_swap"),
            admin: false,
        },
        CheckInfo {
            id: "overlays",
            title: tr!("setup.overlays"),
            about: tr!("setup.rivatuner_afterburner_overlays_can_crash_frame"),
            admin: false,
        },
        CheckInfo {
            id: "memory",
            title: tr!("setup.memory_and_disk"),
            about: tr!("setup.ram_and_free_space_on_the"),
            admin: false,
        },
        CheckInfo {
            id: "dlss5",
            title: tr!("setup.dlss_5"),
            about: tr!("setup.when_dlss_5_is_set_up"),
            admin: false,
        },
        CheckInfo {
            id: "files",
            title: tr!("setup.install_files"),
            about: tr!("setup.agility_sdk_dlss_streamline_fsr_xess"),
            admin: false,
        },
    ]
}

/// Whether a check runs before Play: the user's choice, else on unless it needs admin rights.
pub fn before_play(choices: &std::collections::BTreeMap<String, bool>, id: &str) -> bool {
    choices
        .get(id)
        .copied()
        .unwrap_or_else(|| checks().into_iter().any(|c| c.id == id && !c.admin))
}

// ---------------------------------------------------------------------------------------------
// Facts about the PC

#[derive(Clone, Debug, Default, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Gpu {
    pub name: String,
    pub pnp: String,
    pub driver_version: String,
    pub vram_bytes: f64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Facts {
    pub gpus: Vec<Gpu>,
    pub ram_bytes: f64,
    pub paging_files: Vec<String>,
    pub existing_page_files: Vec<String>,
    pub hags: Option<u32>,
    pub gpu_pref: Option<String>,
    /// Drive letter → free bytes.
    pub free: std::collections::BTreeMap<String, f64>,
}

impl Facts {
    /// The card the game runs on: the first NVIDIA/AMD/Intel one with video memory.
    pub fn main_gpu(&self) -> Option<&Gpu> {
        self.gpus
            .iter()
            .max_by(|a, b| a.vram_bytes.total_cmp(&b.vram_bytes))
    }
    pub fn vendor(&self) -> &'static str {
        match self.main_gpu().map(|g| g.pnp.to_ascii_uppercase()) {
            Some(p) if p.contains("VEN_10DE") => "nvidia",
            Some(p) if p.contains("VEN_1002") => "amd",
            Some(p) if p.contains("VEN_8086") => "intel",
            _ => "",
        }
    }
}

const FACTS_PS: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
$cls = 'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}'
$mem = @{}
Get-ChildItem $cls | ForEach-Object {
  $p = Get-ItemProperty $_.PSPath
  if ($p.DriverDesc -and $p.'HardwareInformation.qwMemorySize') { $mem[$p.DriverDesc] = [double]$p.'HardwareInformation.qwMemorySize' }
}
$gpus = @(Get-CimInstance Win32_VideoController | Where-Object { $_.PNPDeviceID -like 'PCI\*' } | ForEach-Object {
  $v = if ($mem.ContainsKey($_.Name)) { $mem[$_.Name] } else { [double]$_.AdapterRAM }
  @{ name = $_.Name; pnp = $_.PNPDeviceID; driverVersion = $_.DriverVersion; vramBytes = $v }
})
$mm = Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management'
$hags = (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\GraphicsDrivers').HwSchMode
$pref = $null
if ($env:PL_EXE) { $pref = (Get-ItemProperty 'HKCU:\Software\Microsoft\DirectX\UserGpuPreferences').($env:PL_EXE) }
$free = @{}
foreach ($d in ($env:PL_DRIVES -split ',' | Where-Object { $_ })) { $x = (Get-PSDrive $d).Free; if ($x -ne $null) { $free[$d] = [double]$x } }
@{ gpus = $gpus; ramBytes = [double](Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory;
   pagingFiles = @($mm.PagingFiles); existingPageFiles = @($mm.ExistingPageFiles);
   hags = $hags; gpuPref = $pref; free = $free } | ConvertTo-Json -Depth 4 -Compress
"#;

fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

/// One PowerShell call for everything Windows knows (about a second).
/// The main graphics card's name, read once per launcher run.
pub fn main_gpu_name() -> Option<String> {
    main_gpu().map(|(g, _)| g.name)
}

/// The main graphics card and its vendor (`nvidia`, `amd`, `intel` or ""), read once per
/// launcher run.
pub fn main_gpu() -> Option<(Gpu, &'static str)> {
    static GPU: std::sync::OnceLock<Option<(Gpu, &'static str)>> = std::sync::OnceLock::new();
    GPU.get_or_init(|| {
        let f = read_facts(None, &[]);
        let vendor = f.vendor();
        f.main_gpu().cloned().map(|g| (g, vendor))
    })
    .clone()
}

pub fn read_facts(exe: Option<&Path>, drives: &[String]) -> Facts {
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", FACTS_PS])
        .env(
            "PL_EXE",
            exe.map(|e| e.display().to_string()).unwrap_or_default(),
        )
        .env("PL_DRIVES", drives.join(","));
    hidden(&mut cmd)
        .output()
        .ok()
        .and_then(|o| serde_json::from_slice(&o.stdout).ok())
        .unwrap_or_default()
}

fn drive_of(p: &Path) -> Option<String> {
    let s = p.display().to_string();
    let s = s.trim_start_matches(r"\\?\");
    let c = s.chars().next()?;
    (s.chars().nth(1) == Some(':') && c.is_ascii_alphabetic())
        .then(|| c.to_ascii_uppercase().to_string())
}

// ---------------------------------------------------------------------------------------------
// Pure parts (tested)

/// NVIDIA's version from Windows' driver version: 32.0.15.7216 → 572.16.
/// The NVIDIA driver the DLSS 5 model (310.9.16) declares it needs.
pub const DLSS5_MIN_DRIVER: (u32, u32) = (615, 0);

pub fn nvidia_version(windows_version: &str) -> Option<(u32, u32)> {
    let parts: Vec<u32> = windows_version
        .split('.')
        .filter_map(|p| p.parse().ok())
        .collect();
    let [_, _, c, d] = parts[..] else { return None };
    let joined = (c % 10) * 10000 + d;
    Some((joined / 100, joined % 100))
}

pub const MIN_NVIDIA_DRIVER: (u32, u32) = (572, 16);

#[derive(Debug, PartialEq)]
pub enum Pagefile {
    None,
    Managed,
    /// Combined maximum of the fixed pagefiles, MB.
    Custom(u64),
}

/// From the `PagingFiles` lines: `C:\pagefile.sys 0 0` is system managed, `?:\pagefile.sys` is
/// "all drives managed", `C:\pagefile.sys 4096 8192` is fixed.
pub fn parse_pagefile(lines: &[String]) -> Pagefile {
    let mut total = 0u64;
    let mut any = false;
    for l in lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
        any = true;
        let l = l.trim_start_matches(r"\??\");
        if l.starts_with('?') {
            return Pagefile::Managed;
        }
        let mut nums = l.rsplitn(3, ' ');
        let max = nums.next().and_then(|n| n.parse::<u64>().ok());
        let init = nums.next().and_then(|n| n.parse::<u64>().ok());
        match (init, max) {
            (Some(0), Some(0)) | (None, None) => return Pagefile::Managed,
            (_, Some(m)) => total += m,
            _ => {}
        }
    }
    if !any {
        Pagefile::None
    } else {
        Pagefile::Custom(total)
    }
}

/// The `UserGpuPreferences` value with GpuPreference=2 (high performance), other fields kept.
pub fn high_performance_value(current: &str) -> String {
    let mut v = String::from("GpuPreference=2;");
    for f in current.split(';').map(str::trim).filter(|f| !f.is_empty()) {
        if !f.to_ascii_lowercase().starts_with("gpupreference=") {
            v.push_str(f);
            v.push(';');
        }
    }
    v
}

pub fn is_high_performance(value: &str) -> bool {
    value
        .split(';')
        .filter_map(|f| f.split_once('='))
        .any(|(k, v)| k.trim().eq_ignore_ascii_case("GpuPreference") && v.trim() == "2")
}

const REMAPPERS: &[(&str, &str)] = &[
    ("ds4windows.exe", "DS4Windows"),
    ("dsx.exe", "DSX"),
    ("rewasd.exe", "reWASD"),
    ("rewasdengine.exe", "reWASD"),
    ("x360ce.exe", "x360ce"),
    ("joytokey.exe", "JoyToKey"),
    ("antimicrox.exe", "AntiMicroX"),
];
const OVERLAYS: &[(&str, &str)] = &[
    ("rtss.exe", "RivaTuner Statistics Server"),
    ("msiafterburner.exe", "MSI Afterburner"),
];

fn running_of(list: &[(&str, &'static str)], procs: &[String]) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = list
        .iter()
        .filter(|(exe, _)| procs.iter().any(|p| p.eq_ignore_ascii_case(exe)))
        .map(|(_, n)| *n)
        .collect();
    v.dedup();
    v
}

pub fn check_game_files(game_dir: &Path, exe_name: &str) -> Check {
    let title = tr!("setup.game_files");
    if game_dir.as_os_str().is_empty() {
        return Check::new(
            "gamefiles",
            title,
            Status::Info,
            tr!("setup.set_the_game_folder_under_paths"),
        );
    }
    let mut header = [0u8; 2];
    let ok_header = fs::File::open(game_dir.join(exe_name))
        .and_then(|mut f| f.read_exact(&mut header))
        .is_ok()
        && &header == b"MZ";
    if !ok_header {
        return Check::new(
            "gamefiles",
            title,
            Status::Bad,
            tr!(
                "setup.is_missing_or_not_a_program",
                exe_name = exe_name,
                a0 = game_dir.display()
            ),
        );
    }
    let missing: Vec<&str> = ["appdata0.rpf", r"data\ttdb\graphics\ttdb_graphics.ttpf"]
        .into_iter()
        .filter(|p| !game_dir.join(p).is_file())
        .collect();
    if missing.is_empty() {
        Check::new(
            "gamefiles",
            title,
            Status::Ok,
            tr!("setup.the_files_the_game_checks_at_2"),
        )
    } else {
        Check::new(
            "gamefiles",
            title,
            Status::Bad,
            tr!(
                "setup.missing_re_copy_the_game_dump",
                missing = missing.join(", ")
            ),
        )
    }
}

/// Whether `dir` came with the layer: it is in the exe's folder, or in the `target` folder of the
/// same build from source.
fn beside_layer(dir: &Path, exe: &Path) -> bool {
    let Some(own) = exe.parent() else { return false };
    let lower = |p: &Path| std::path::PathBuf::from(p.to_string_lossy().replace('/', "\\").to_lowercase());
    let (dir, own) = (lower(dir), lower(own));
    let target = own.ancestors().take(4).find(|a| a.file_name().is_some_and(|n| n == "target"));
    dir.starts_with(&own) || target.is_some_and(|t| dir.starts_with(t))
}

pub fn check_shader_replace(inst: &Install, root: &Root, wanted: bool) -> Check {
    let title = tr!("setup.shader_replacements");
    if inst.shader_replace.trim().is_empty() {
        let note = if wanted {
            tr!("setup.no_shader_replace_folder_is_set")
        } else {
            tr!("setup.none_set_larp_needs_none")
        };
        let status = if wanted {
            Status::Warn
        } else {
            Status::Ok
        };
        return Check::new("shaders", title, status, note);
    }
    let dir = root.resolve(&inst.shader_replace);
    let Ok(rd) = fs::read_dir(&dir) else {
        return Check::new(
            "shaders",
            title,
            Status::Bad,
            tr!("setup.folder_not_found", a0 = dir.display()),
        );
    };
    let names: Vec<String> = rd
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_lowercase())
        .collect();
    if names.iter().any(|n| n == ".shader-pack-version") {
        return Check::new(
            "shaders",
            title,
            Status::Bad,
            tr!("setup.holds_a_victory_revictory_shader_pack"),
        );
    }
    if names.is_empty() {
        return Check::new(
            "shaders",
            title,
            Status::Bad,
            tr!("setup.the_folder_is_empty_re_extract"),
        );
    }
    if wanted && !beside_layer(&dir, &root.resolve(&inst.exe)) {
        return Check::new("shaders", title, Status::Warn, tr!("setup.shaders_from_elsewhere", dir = dir.display()));
    }
    Check::new(
        "shaders",
        title,
        Status::Ok,
        tr!("setup.files_in", len = names.len(), a1 = dir.display()),
    )
}

// ---------------------------------------------------------------------------------------------
// Install files (runtimes.json)

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RtFile {
    pub name: String,
    pub sha256: String,
    /// For files with no published hash: their size tells builds apart.
    pub size: Option<u64>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Component {
    pub id: String,
    pub label: String,
    pub folder: String,
    pub install_field: Option<String>,
    pub required: bool,
    pub kinds: Vec<String>,
    pub purpose: String,
    pub files: Vec<RtFile>,
    pub check: Vec<String>,
    /// Shown only once its folder exists (DLSS 5).
    pub opt_in: bool,
    /// Builds of one thing, of which one is enough (the DLSS 5 model).
    pub variant_of: Option<String>,
    pub gpu: Option<String>,
    /// The library this is (part of) and its version, for the shared libraries folder.
    pub library: String,
    pub version: String,
    /// The library works without it.
    pub extra: bool,
    /// Few need this library: it isn't among the ones Get missing fetches.
    pub optional: bool,
    /// Only for the shared libraries, or for a layer type that names this version.
    pub library_only: bool,
    /// Where the script gets it; neither = it can only be added from a file.
    pub archive: Option<String>,
    pub base: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Runtimes {
    pub components: Vec<Component>,
}

pub fn runtimes() -> Runtimes {
    serde_json::from_str(include_str!("../../release-scripts/runtimes.json")).unwrap_or_default()
}

/// The script in the launcher's `scripts` folder that gets a component.
pub fn script_for(id: &str) -> &'static str {
    match id {
        "D3D12" => "Get-D3D12.cmd",
        "D3D12v614" => "Get-D3D12-1.614.1.cmd",
        "DLSS" | "DLSSRR" => "Get-DLSS.cmd",
        "Streamline" => "Get-Streamline.cmd",
        "MFG" => "Get-MFG-Unlocker.cmd",
        "FSR" => "Get-FSR.cmd",
        "XeSS" => "Get-XeSS.cmd",
        "SDL3" => "Get-SDL3.cmd",
        "FrameWarp" => "Get-FrameWarp.cmd",
        "DLSS5Runtime"
        | "DLSS5ModelRTX50"
        | "DLSS5ModelRTX20to40"
        | "DLSS5Addon"
        | "ReShadeAddon" => "Get-DLSS5.cmd",
        _ => "Get-All.cmd",
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileResult {
    pub component: String,
    pub label: String,
    pub purpose: String,
    pub folder: String,
    pub required: bool,
    pub status: Status,
    pub detail: String,
    pub missing: Vec<String>,
    pub different: Vec<String>,
    pub script: String,
    /// A folder was chosen for it on the layer's Files tab.
    pub chosen: bool,
    /// The folder beside the exe its files are copied into before each run ("" = none).
    pub copy_to: String,
    /// Files in that folder that differ from the source and were not replaced.
    pub copy_blocked: Vec<String>,
    /// The library it is part of ("" = none), and the libraries folder if this layer has that
    /// one shared ("" = it hasn't).
    pub library: String,
    pub shared_from: String,
}

fn install_field<'a>(inst: &'a Install, field: &str) -> &'a str {
    match field {
        "dlssPath" => &inst.dlss_path,
        "streamlineDir" => &inst.streamline_dir,
        "sdlPath" => &inst.sdl_path,
        _ => "",
    }
}

/// A component is for this layer kind: listed by kind, or a larp-family kind of its own
/// (larp-more-better, MiniXS) where `larp` is listed.
pub fn for_kind(c: &Component, kind: &str) -> bool {
    c.kinds.is_empty()
        || c.kinds.iter().any(|k| k == kind)
        || (matches!(kind, "larp-more-better" | "minixs") && c.kinds.iter().any(|k| k == "larp"))
}

/// A component is for this layer: its type names that library at that version, or doesn't name
/// the library and the component lists the type.
fn applies(c: &Component, id: &str, kind: Option<&Kind>) -> bool {
    match kind.and_then(|k| k.libraries.get(&c.library)).filter(|l| !l.version.is_empty()) {
        Some(l) => l.version == c.version && (!c.library_only || c.required),
        None => !c.library_only && for_kind(c, id),
    }
}

/// The folder a component's files are in for this layer: the shared libraries folder when the
/// layer uses it for this one, else a folder chosen on the Files tab, else the layer's own field (DLSS, Streamline, SDL), else its usual folder beside the exe
/// (the DLSS 5 ones in the layer's DLSS 5 folder).
pub fn component_dir(inst: &Install, root: &Root, c: &Component) -> (PathBuf, bool) {
    // A shared library: there only when its files were found right.
    if let Some(p) = inst.shared.get(&c.library) {
        let dir = if p.is_file() { p.parent().unwrap_or(p) } else { p };
        return (dir.to_path_buf(), true);
    }
    if let Some(d) = inst.file_dirs.get(&c.id).filter(|d| !d.trim().is_empty()) {
        return (root.resolve(d), true);
    }
    let exe = root.resolve(&inst.exe);
    let exe_dir = exe.parent().unwrap_or(Path::new(".")).to_path_buf();
    let set = c
        .install_field
        .as_deref()
        .map(|f| install_field(inst, f))
        .unwrap_or("");
    if !set.trim().is_empty() {
        return (root.resolve(set), true);
    }
    if let Some(rest) = c
        .folder
        .strip_prefix("dlss5")
        .filter(|r| r.is_empty() || r.starts_with('\\'))
    {
        let base = crate::dlss5::folder(&exe);
        let rest = rest.trim_start_matches('\\');
        return (if rest.is_empty() { base } else { base.join(rest) }, false);
    }
    if c.folder.is_empty() {
        (exe_dir, false)
    } else {
        (exe_dir.join(&c.folder), false)
    }
}

/// The files a component's copy brings (the ones the layer loads), as (source, target), for a
/// layer that has it copied beside its exe; files already there and the same are left out.
/// Returns the copies to make and the names that differ there (never replaced).
pub fn copies_for(inst: &Install, root: &Root, c: &Component) -> (Vec<(PathBuf, PathBuf)>, Vec<String>) {
    let Some(sub) = inst.file_copy.get(&c.id).filter(|s| !s.trim().is_empty()) else {
        return (vec![], vec![]);
    };
    // Read from the shared folder instead.
    if inst.shared.contains_key(&c.library) {
        return (vec![], vec![]);
    }
    let exe = root.resolve(&inst.exe);
    let exe_dir = exe.parent().unwrap_or(Path::new(".")).to_path_buf();
    let target = if sub.trim() == "." { exe_dir } else { exe_dir.join(sub.trim()) };
    let (src, _) = component_dir(inst, root, c);
    if src == target {
        return (vec![], vec![]);
    }
    let (mut todo, mut blocked) = (vec![], vec![]);
    for name in &c.check {
        let from = src.join(name);
        if !from.is_file() {
            continue;
        }
        let to = target.join(name);
        if !to.is_file() {
            todo.push((from, to));
        } else if fs::metadata(&to).map(|m| m.len()).ok() != fs::metadata(&from).map(|m| m.len()).ok()
            || crate::util::sha256_file(&to).ok() != crate::util::sha256_file(&from).ok()
        {
            blocked.push(name.clone());
        }
    }
    (todo, blocked)
}

/// Before a Play or Preload: copies each component the layer wants beside its exe. Returns a
/// note per file left alone because a different one is there.
pub fn copy_for_run(inst: &Install, root: &Root) -> Vec<String> {
    let rt = runtimes();
    let mut notes = vec![];
    for c in rt.components.iter().filter(|c| inst.file_copy.contains_key(&c.id)) {
        let (todo, blocked) = copies_for(inst, root, c);
        for (from, to) in todo {
            if let Some(d) = to.parent() {
                let _ = fs::create_dir_all(d);
            }
            match fs::copy(&from, &to) {
                Ok(_) => crate::log(root, &format!("files: {} copied to {}", from.display(), to.display())),
                Err(x) => notes.push(format!("{}: {x}", to.display())),
            }
        }
        for b in blocked {
            notes.push(tr!("setup.copy_blocked", name = b, label = c.label));
        }
    }
    notes
}

/// Replaces the different files a component's copy left alone: the old ones go to `_to_delete`.
pub fn replace_copies(inst: &Install, root: &Root, id: &str) -> anyhow::Result<usize> {
    let rt = runtimes();
    let Some(c) = rt.components.iter().find(|c| c.id == id) else {
        anyhow::bail!(tr!("setup.unknown_component", id = id));
    };
    let (_, blocked) = copies_for(inst, root, c);
    let exe = root.resolve(&inst.exe);
    let exe_dir = exe.parent().unwrap_or(Path::new(".")).to_path_buf();
    let sub = inst.file_copy.get(id).cloned().unwrap_or_default();
    let target = if sub.trim() == "." { exe_dir } else { exe_dir.join(sub.trim()) };
    let bin = root.root.join("_to_delete").join(format!("files-{}", crate::util::now_stamp()));
    for name in &blocked {
        fs::create_dir_all(&bin)?;
        let p = target.join(name);
        crate::util::move_path(&p, &bin.join(name))?;
    }
    let n = blocked.len();
    copy_for_run(inst, root);
    Ok(n)
}

/// Every runtime component of the install's kind: present, the published file (by SHA-256),
/// another version, or missing.
/// A copy of one of a component's files found on this PC.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundFile {
    pub path: String,
    pub bytes: u64,
    /// Its SHA-256 is the one runtimes.json names (the build Vice Deck knows).
    pub known: bool,
    /// The layer whose folder it is in, if any.
    pub layer: String,
}

fn look_in(dir: &Path, name: &str, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth > 0 {
                look_in(&p, name, depth - 1, out);
            }
        } else if e.file_name().to_string_lossy().eq_ignore_ascii_case(name) {
            out.push(p);
        }
    }
}

/// Looks for the first file of a component (Frame Warp's `nvngx_latewarp.dll`) in every
/// layer's folders, NVIDIA's model folder and Downloads.
pub fn find_component(root: &Root, installs: &[Install], id: &str) -> Vec<FoundFile> {
    let rt = runtimes();
    let Some(c) = rt.components.iter().find(|c| c.id == id) else { return vec![] };
    let Some(file) = c.files.first() else { return vec![] };
    let mut places: Vec<(PathBuf, u32, String)> = vec![];
    for i in installs {
        let exe = root.resolve(&i.exe);
        let Some(d) = exe.parent() else { continue };
        places.push((d.to_path_buf(), 2, i.name.clone()));
        places.push((component_dir(i, root, c).0, 0, i.name.clone()));
    }
    if let Ok(pd) = std::env::var("ProgramData") {
        places.push((PathBuf::from(pd).join("NVIDIA").join("NGX").join("models"), 4, String::new()));
    }
    if let Ok(home) = std::env::var("USERPROFILE") {
        places.push((PathBuf::from(&home).join("Downloads"), 2, String::new()));
        places.push((PathBuf::from(&home).join("Desktop"), 2, String::new()));
    }
    let mut seen: Vec<PathBuf> = vec![];
    let mut out = vec![];
    for (dir, depth, layer) in places {
        let mut hits = vec![];
        look_in(&dir, &file.name, depth, &mut hits);
        for p in hits {
            let key = fs::canonicalize(&p).unwrap_or(p.clone());
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            let sha = crate::util::sha256_file(&p).unwrap_or_default();
            out.push(FoundFile {
                bytes: fs::metadata(&p).map(|m| m.len()).unwrap_or(0),
                known: !file.sha256.is_empty() && sha.eq_ignore_ascii_case(&file.sha256),
                path: p.display().to_string(),
                layer: layer.clone(),
            });
        }
    }
    out
}

/// Puts a file the person picked (or one found) where this layer looks for the component.
/// A different file already there goes to `_to_delete`. Returns where it went.
pub fn import_component_file(inst: &Install, root: &Root, id: &str, src: &Path) -> anyhow::Result<PathBuf> {
    let rt = runtimes();
    let Some(c) = rt.components.iter().find(|c| c.id == id) else {
        anyhow::bail!(tr!("setup.unknown_component", id = id));
    };
    let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if !c.files.iter().any(|f| f.name.eq_ignore_ascii_case(&name)) {
        anyhow::bail!(tr!(
            "setup.not_a_file_of",
            file = name,
            label = c.label,
            names = c.files.iter().map(|f| f.name.clone()).collect::<Vec<_>>().join(", ")
        ));
    }
    let (dir, _) = component_dir(inst, root, c);
    fs::create_dir_all(&dir)?;
    let dest = dir.join(&name);
    if dest.exists() {
        if crate::util::sha256_file(&dest).ok() == crate::util::sha256_file(src).ok() {
            return Ok(dest);
        }
        crate::util::move_to_delete(&root.root, &dest).or_else(|_| {
            crate::util::move_to_delete(dir.parent().unwrap_or(&dir), &dest)
        })?;
    }
    fs::copy(src, &dest)?;
    Ok(dest)
}

pub fn check_files(inst: &Install, root: &Root, rt: &Runtimes, kind: Option<&Kind>) -> Vec<FileResult> {
    let exe = root.resolve(&inst.exe);
    let exe_dir = exe.parent().unwrap_or(Path::new(".")).to_path_buf();
    let mut out = vec![];
    let _ = &exe_dir;
    for c in rt
        .components
        .iter()
        .filter(|c| applies(c, &inst.kind, kind))
        .filter(|c| !c.opt_in || crate::dlss5::folder(&exe).is_dir())
    {
        let (folder, chosen) = component_dir(inst, root, c);
        let (_, copy_blocked) = copies_for(inst, root, c);
        let (mut missing, mut different) = (vec![], vec![]);
        for name in &c.check {
            let p = folder.join(name);
            if !p.is_file() {
                missing.push(name.clone());
                continue;
            }
            let f = c.files.iter().find(|f| &f.name == name);
            if let Some(size) = f.and_then(|f| f.size) {
                if fs::metadata(&p).map(|m| m.len()).ok() != Some(size) {
                    different.push(name.clone());
                    continue;
                }
            }
            let want = f.map(|f| f.sha256.to_lowercase()).filter(|h| !h.is_empty());
            if want.is_some() {
                let have = crate::util::sha256_file(&p).ok().map(|h| h.to_lowercase());
                if have != want {
                    different.push(name.clone());
                }
            }
        }
        let script = script_for(&c.id).to_string();
        let (status, detail) = if missing.len() == c.check.len() {
            if c.required {
                (
                    Status::Bad,
                    tr!(
                        "setup.missing_from_get_it_with",
                        a0 = folder.display(),
                        purpose = c.purpose,
                        script = script
                    ),
                )
            } else {
                (
                    Status::Info,
                    tr!(
                        "setup.not_installed_get_it_with_if",
                        purpose = c.purpose,
                        script = script
                    ),
                )
            }
        } else if !missing.is_empty() {
            (
                Status::Warn,
                tr!(
                    "setup.incomplete_in_missing_run_again",
                    a0 = folder.display(),
                    missing = missing.join(", "),
                    script = script
                ),
            )
        } else if !different.is_empty() {
            (
                Status::Info,
                tr!(
                    "setup.present_in_but_differ_from_another",
                    a0 = folder.display(),
                    different = different.join(", "),
                    label = c.label
                ),
            )
        } else {
            (Status::Ok, tr!("setup.verified_in", a0 = folder.display()))
        };
        out.push(FileResult {
            component: c.id.clone(),
            label: c.label.clone(),
            purpose: c.purpose.clone(),
            folder: folder.display().to_string(),
            required: c.required,
            status,
            detail,
            missing,
            different,
            script,
            chosen,
            copy_to: inst.file_copy.get(&c.id).cloned().unwrap_or_default(),
            copy_blocked,
            library: c.library.clone(),
            shared_from: String::new(),
        });
    }
    // Builds of one thing: show the one that's there, else the first.
    let mut seen: Vec<String> = vec![];
    let comps = &rt.components;
    let variant = |id: &str| {
        comps
            .iter()
            .find(|c| c.id == id)
            .and_then(|c| c.variant_of.clone())
    };
    let keep: Vec<bool> = out
        .iter()
        .map(|r| match variant(&r.component) {
            None => true,
            Some(v) => {
                if seen.contains(&v) {
                    return false;
                }
                let group: Vec<&FileResult> = out
                    .iter()
                    .filter(|o| variant(&o.component).as_deref() == Some(v.as_str()))
                    .collect();
                let best = group
                    .iter()
                    .find(|o| o.status == Status::Ok)
                    .or_else(|| group.iter().find(|o| o.missing.is_empty()))
                    .unwrap_or(&group[0]);
                if best.component == r.component {
                    seen.push(v);
                    true
                } else {
                    false
                }
            }
        })
        .collect();
    let mut it = keep.into_iter();
    out.retain(|_| it.next().unwrap_or(true));
    out
}

/// The install-files result as one check line.
pub fn files_check(inst: &Install, root: &Root, kind: Option<&Kind>) -> Check {
    let r = check_files(inst, root, &runtimes(), kind);
    let bad: Vec<&FileResult> = r.iter().filter(|f| f.status == Status::Bad).collect();
    let warn: Vec<&FileResult> = r.iter().filter(|f| f.status == Status::Warn).collect();
    let title = tr!("setup.install_files");
    if !bad.is_empty() {
        let names: Vec<&str> = bad.iter().map(|f| f.label.as_str()).collect();
        return Check::new(
            "files",
            title,
            Status::Bad,
            tr!(
                "setup.missing_tools_check_install_files_says",
                names = names.join(", ")
            ),
        );
    }
    if !warn.is_empty() {
        let names: Vec<&str> = warn.iter().map(|f| f.label.as_str()).collect();
        return Check::new(
            "files",
            title,
            Status::Warn,
            tr!("setup.incomplete", names = names.join(", ")),
        );
    }
    let ok = r.iter().filter(|f| f.status == Status::Ok).count();
    Check::new(
        "files",
        title,
        Status::Ok,
        tr!("setup.required_files_present_verified_by_sha", ok = ok),
    )
}

// ---------------------------------------------------------------------------------------------
// Running checks

pub struct Ctx<'a> {
    pub root: &'a Root,
    pub install: Option<&'a Install>,
    pub kind: Option<&'a Kind>,
    pub game_dir: PathBuf,
    pub game_exe_name: String,
}

/// Run the checks named (all when `ids` is empty). Facts are read once.
pub fn run(ids: &[String], ctx: &Ctx) -> Vec<Check> {
    let want = |id: &str| ids.is_empty() || ids.iter().any(|i| i == id);
    let exe = ctx.install.map(|i| ctx.root.resolve(&i.exe));
    let needs_facts = [
        "gpu",
        "driver",
        "pagefile",
        "nvprofile",
        "gpupref",
        "hags",
        "memory",
        "dlss5",
    ]
    .iter()
    .any(|i| want(i));
    let mut drives = vec![];
    if let Some(d) = std::env::var("SystemDrive")
        .ok()
        .as_deref()
        .and_then(|s| drive_of(Path::new(s)))
    {
        drives.push(d);
    }
    if let Some(d) = ctx
        .install
        .and_then(|i| drive_of(&ctx.root.resolve(&i.cache_dir)))
    {
        drives.push(d);
    }
    let facts = if needs_facts {
        read_facts(exe.as_deref(), &drives)
    } else {
        Facts::default()
    };
    let procs = if want("remappers") || want("overlays") {
        crate::procs::running_names()
    } else {
        vec![]
    };
    let mut out = vec![];
    for c in checks().into_iter().filter(|c| want(c.id)) {
        if let Some(chk) = one(c.id, ctx, &facts, &procs, exe.as_deref(), &drives) {
            out.push(chk);
        }
    }
    out
}

fn one(
    id: &str,
    ctx: &Ctx,
    facts: &Facts,
    procs: &[String],
    exe: Option<&Path>,
    drives: &[String],
) -> Option<Check> {
    let nvidia = facts.vendor() == "nvidia";
    Some(match id {
        "gpu" => match facts.main_gpu() {
            None => Check::new(
                id,
                tr!("setup.graphics_card"),
                Status::Info,
                tr!("setup.could_not_be_read"),
            ),
            Some(g) => {
                let d = tr!(
                    "setup.gb_video_memory",
                    name = g.name,
                    a1 = format!("{:.0}", g.vram_bytes / (1u64 << 30) as f64)
                );
                match facts.vendor() {
                    "nvidia" => Check::new(id, tr!("setup.graphics_card"), Status::Ok, d),
                    "amd" => Check::new(
                        id,
                        tr!("setup.graphics_card"),
                        Status::Info,
                        tr!("setup.amd_support_is_experimental_in_the", d = d),
                    ),
                    _ => Check::new(
                        id,
                        tr!("setup.graphics_card"),
                        Status::Warn,
                        tr!("setup.not_an_nvidia_or_amd_card", d = d),
                    ),
                }
            }
        },
        "driver" => {
            let g = facts.main_gpu()?;
            if !nvidia {
                return None;
            }
            let (maj, min) = nvidia_version(&g.driver_version)?;
            if (maj, min) >= MIN_NVIDIA_DRIVER {
                Check::new(
                    id,
                    tr!("setup.nvidia_driver"),
                    Status::Ok,
                    tr!("setup.version", maj = maj, min = format!("{:02}", min)),
                )
            } else {
                Check::new(
                    id,
                    tr!("setup.nvidia_driver"),
                    Status::Warn,
                    tr!(
                        "setup.version_older_than_update_it_for",
                        maj = maj,
                        min = format!("{:02}", min),
                        a0 = MIN_NVIDIA_DRIVER.0,
                        a1 = format!("{:02}", MIN_NVIDIA_DRIVER.1)
                    ),
                )
            }
        }
        "pagefile" => {
            let title = tr!("setup.windows_pagefile");
            let ram_mb = (facts.ram_bytes / 1048576.0) as u64;
            let wanted = (36 * 1024u64).saturating_sub(ram_mb).max(16 * 1024);
            match parse_pagefile(&facts.paging_files) {
                _ if facts.ram_bytes == 0.0 => {
                    Check::new(id, title, Status::Info, tr!("setup.could_not_be_read"))
                }
                Pagefile::Managed => {
                    let sys = drives.first().cloned().unwrap_or_else(|| "C".into());
                    match facts.free.get(&sys).map(|b| b / (1u64 << 30) as f64) {
                        Some(free) if free < 20.0 => Check::new(
                            id,
                            title,
                            Status::Warn,
                            tr!(
                                "setup.system_managed_but_only_gb_free",
                                free = format!("{:.1}", free),
                                sys = sys
                            ),
                        ),
                        _ => Check::new(
                            id,
                            title,
                            Status::Ok,
                            tr!("setup.system_managed_windows_grows_it_when"),
                        ),
                    }
                }
                Pagefile::Custom(mb) if mb >= wanted => Check::new(
                    id,
                    title,
                    Status::Ok,
                    tr!("setup.fixed_up_to_gb", a0 = mb / 1024),
                ),
                Pagefile::Custom(mb) => Check::new(
                    id,
                    title,
                    Status::Bad,
                    tr!("setup.fixed_and_small_up_to_gb", a0 = mb / 1024),
                )
                .fix(tr!("setup.set_to_system_managed"), true),
                Pagefile::None => Check::new(
                    id,
                    title,
                    Status::Bad,
                    tr!("setup.turned_off_crashes_with_os_error"),
                )
                .fix(tr!("setup.set_to_system_managed"), true),
            }
        }
        "nvprofile" => {
            let title = tr!("setup.nvidia_shader_cache_profile");
            let (exe, kind) = (exe?, ctx.kind?);
            if !nvidia || !exe.is_file() {
                return None;
            }
            let Some(args) = kind.nv_profile.as_ref().filter(|a| a.len() == 1) else {
                return Some(Check::new(
                    id,
                    title,
                    Status::Info,
                    tr!("setup.this_layer_s_command_needs_arguments"),
                ));
            };
            // Asked without changing anything, where the layer can.
            let (args, not_set) = match &kind.nv_profile_check {
                Some(c) => (&c.args, c.not_set),
                None => (args, 2),
            };
            let mut cmd = Command::new(exe);
            cmd.args(args)
                .current_dir(exe.parent().unwrap_or(Path::new(".")));
            match hidden(&mut cmd).status().ok().and_then(|s| s.code()) {
                Some(0) => Check::new(
                    id,
                    title,
                    Status::Ok,
                    tr!("setup.the_driver_s_shader_heap_is"),
                ),
                Some(c) if c == not_set => Check::new(id, title, Status::Warn, tr!("setup.at_the_driver_s_512_mb"))
                    .fix(tr!("setup.apply_nvidia_profile"), false),
                Some(3) => Check::new(
                    id,
                    title,
                    Status::Info,
                    tr!("setup.nothing_to_do_on_this_pc"),
                ),
                _ => Check::new(id, title, Status::Info, tr!("setup.could_not_be_checked")),
            }
        }
        "gpupref" => {
            let title = tr!("setup.gpu_used_by_the_layer");
            let exe = exe?;
            if facts.gpus.len() < 2 {
                return None;
            }
            if facts.gpu_pref.as_deref().is_some_and(is_high_performance) {
                Check::new(id, title, Status::Ok, tr!("setup.set_to_high_performance"))
            } else {
                Check::new(
                    id,
                    title,
                    Status::Warn,
                    tr!(
                        "setup.this_pc_has_gpus_and_isn",
                        len = facts.gpus.len(),
                        a1 = exe.file_name()?.to_string_lossy()
                    ),
                )
                .fix(tr!("setup.use_high_performance_gpu"), false)
            }
        }
        "hags" => {
            if !nvidia {
                return None;
            }
            let title = tr!("setup.hardware_accelerated_gpu_scheduling");
            match facts.hags {
                Some(2) => Check::new(
                    id,
                    title,
                    Status::Ok,
                    tr!("setup.on_needed_for_dlss_frame_generation"),
                ),
                Some(1) => Check::new(
                    id,
                    title,
                    Status::Warn,
                    tr!("setup.off_dlss_frame_generation_can_t"),
                )
                .fix(tr!("setup.turn_on"), true),
                _ => Check::new(id, title, Status::Info, tr!("setup.could_not_be_read")),
            }
        }
        "gamefiles" => check_game_files(&ctx.game_dir, &ctx.game_exe_name),
        "shaders" => check_shader_replace(
            ctx.install?,
            ctx.root,
            ctx.kind.is_some_and(|k| k.needs_shader_replace(true)),
        ),
        "remappers" => {
            let found = running_of(REMAPPERS, procs);
            if found.is_empty() {
                Check::new(
                    id,
                    tr!("setup.controller_remappers"),
                    Status::Ok,
                    tr!("setup.none_running"),
                )
            } else {
                Check::new(
                    id,
                    tr!("setup.controller_remappers"),
                    Status::Warn,
                    tr!(
                        "setup.running_it_can_swap_triggers_and",
                        found = found.join(", ")
                    ),
                )
            }
        }
        "overlays" => {
            let found = running_of(OVERLAYS, procs);
            if found.is_empty() {
                Check::new(
                    id,
                    tr!("setup.overlays"),
                    Status::Ok,
                    tr!("setup.none_running"),
                )
            } else {
                Check::new(
                    id,
                    tr!("setup.overlays"),
                    Status::Warn,
                    tr!(
                        "setup.running_its_overlay_can_crash_frame",
                        found = found.join(", ")
                    ),
                )
            }
        }
        "memory" => {
            let mut notes = vec![];
            let mut status = Status::Ok;
            let ram = facts.ram_bytes / (1u64 << 30) as f64;
            if ram > 0.0 {
                if ram < 15.0 {
                    status = Status::Warn;
                    notes.push(tr!(
                        "setup.gb_ram_16_gb_or_more",
                        ram = format!("{:.0}", ram)
                    ));
                } else {
                    notes.push(tr!("setup.gb_ram", ram = format!("{:.0}", ram)));
                }
            }
            if let Some(d) = ctx
                .install
                .and_then(|i| drive_of(&ctx.root.resolve(&i.cache_dir)))
            {
                if let Some(free) = facts.free.get(&d).map(|b| b / (1u64 << 30) as f64) {
                    if free < 20.0 {
                        status = Status::Warn;
                        notes.push(tr!(
                            "setup.only_gb_free_on_the_shader",
                            free = format!("{:.0}", free),
                            d = d
                        ));
                    } else {
                        notes.push(tr!(
                            "setup.gb_free_on_the_shader_cache",
                            free = format!("{:.0}", free),
                            d = d
                        ));
                    }
                }
            }
            if notes.is_empty() {
                Check::new(
                    id,
                    tr!("setup.memory_and_disk"),
                    Status::Info,
                    tr!("setup.could_not_be_read"),
                )
            } else {
                Check::new(id, tr!("setup.memory_and_disk"), status, notes.join(" "))
            }
        }
        "files" => files_check(ctx.install?, ctx.root, ctx.kind),
        "dlss5" => {
            let title = tr!("setup.dlss_5");
            let exe = exe?;
            let st = crate::dlss5::status(exe);
            if !st.exists {
                Check::new(
                    id,
                    title,
                    Status::Info,
                    tr!("setup.not_set_up_experimental_get_it"),
                )
            } else if !st.ready {
                Check::new(
                    id,
                    title,
                    Status::Warn,
                    tr!(
                        "setup.is_missing_run_scripts_get_dlss5",
                        folder = st.folder,
                        missing = st.missing.join(", ")
                    ),
                )
            } else {
                let gpu = facts.main_gpu().map(|g| g.name.clone()).unwrap_or_default();
                let driver = facts
                    .main_gpu()
                    .and_then(|g| nvidia_version(&g.driver_version));
                if let Some((maj, min)) = driver.filter(|d| *d < DLSS5_MIN_DRIVER) {
                    return Some(Check::new(
                        id,
                        title,
                        Status::Warn,
                        tr!(
                            "setup.files_ready_but_the_dlss_5",
                            a0 = DLSS5_MIN_DRIVER.0,
                            a1 = format!("{:02}", DLSS5_MIN_DRIVER.1),
                            maj = maj,
                            min = format!("{:02}", min)
                        ),
                    ));
                }
                match (crate::dlss5::gpu_tier(&gpu), st.model.as_str()) {
                    (None, _) => Check::new(
                        id,
                        title,
                        Status::Warn,
                        tr!(
                            "setup.has_no_dlss_5_it_needs",
                            a0 = if gpu.is_empty() {
                                tr!("setup.this_pc")
                            } else {
                                &gpu
                            }
                        ),
                    ),
                    (Some("RTX20-40"), "RTX50") => Check::new(
                        id,
                        title,
                        Status::Bad,
                        tr!(
                            "setup.the_model_in_is_nvidia_s",
                            folder = st.folder,
                            gpu = gpu
                        ),
                    ),
                    (Some("RTX50"), "RTX20-40") => Check::new(
                        id,
                        title,
                        Status::Info,
                        tr!("setup.ready_with_the_patched_rtx_20", gpu = gpu),
                    ),
                    (_, "other") => Check::new(
                        id,
                        title,
                        Status::Info,
                        tr!("setup.ready_with", model_label = st.model_label),
                    ),
                    _ => Check::new(
                        id,
                        title,
                        Status::Ok,
                        tr!(
                            "setup.ready_in_turn_it_on_in",
                            folder = st.folder,
                            model_label = st.model_label
                        ),
                    ),
                }
            }
        }
        _ => return None,
    })
}

// ---------------------------------------------------------------------------------------------
// Fixes

/// Run a PowerShell script as administrator; one Windows prompt. Errors if it was declined.
fn elevated(script: &str) -> Result<()> {
    run_powershell_as(script, true)
}

/// Runs `script` in PowerShell, as administrator (Windows' UAC prompt) when `admin`, and fails
/// when it fails or the prompt is declined. The script goes in as -EncodedCommand, so no
/// quoting is involved.
fn run_powershell_as(script: &str, admin: bool) -> Result<()> {
    let params = format!(
        "-NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand {}",
        encode_command(script)
    );
    match shell_run("powershell.exe", &params, None, admin)? {
        0 => Ok(()),
        code => bail!(tr!("setup.admin_command_failed", code = code)),
    }
}

/// PowerShell's -EncodedCommand form: base64 of the UTF-16LE text.
fn encode_command(script: &str) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    let mut out = String::with_capacity(bytes.len() * 4 / 3 + 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= c.len() {
                out.push(A[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Starts `file` through the Windows shell, with the "runas" verb (a UAC prompt) when `admin`,
/// hidden, waits for it and returns its exit code. A declined prompt is its own error.
#[cfg(windows)]
fn shell_run(file: &str, params: &str, dir: Option<&Path>, admin: bool) -> Result<u32> {
    use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED};
    use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
    use windows::Win32::UI::Shell::{
        SEE_MASK_NO_CONSOLE, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    use windows::core::PCWSTR;
    let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (verb, file_w, params_w) = (w(if admin { "runas" } else { "open" }), w(file), w(params));
    let dir_w = dir.map(|d| w(&d.display().to_string()));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NO_CONSOLE,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file_w.as_ptr()),
        lpParameters: PCWSTR(params_w.as_ptr()),
        lpDirectory: dir_w
            .as_ref()
            .map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    if let Err(e) = unsafe { ShellExecuteExW(&mut info) } {
        if e.code() == ERROR_CANCELLED.to_hresult() {
            bail!(tr!("setup.admin_prompt_declined"));
        }
        bail!(tr!(
            "setup.admin_start_failed",
            file = file,
            e = e.message()
        ));
    }
    if info.hProcess.is_invalid() {
        bail!(tr!(
            "setup.admin_start_failed",
            file = file,
            e = tr!("setup.no_process")
        ));
    }
    let mut code = 1u32;
    unsafe {
        WaitForSingleObject(info.hProcess, INFINITE);
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
    }
    Ok(code)
}

#[cfg(not(windows))]
fn shell_run(_file: &str, _params: &str, _dir: Option<&Path>, _admin: bool) -> Result<u32> {
    bail!(tr!("setup.windows_only"))
}

pub fn apply(id: &str, ctx: &Ctx) -> Result<String> {
    match id {
        "pagefile" => {
            let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
            elevated(&format!(
                "Set-ItemProperty -Path 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Memory Management' -Name PagingFiles -Type MultiString -Value '{drive}\\pagefile.sys 0 0'"
            ))?;
            Ok(tr!("setup.pagefile_set_to_system_managed_restart").to_string())
        }
        "hags" => {
            elevated(
                "Set-ItemProperty -Path 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\GraphicsDrivers' -Name HwSchMode -Type DWord -Value 2",
            )?;
            Ok(tr!("setup.hardware_accelerated_gpu_scheduling_turned_on").to_string())
        }
        "nvprofile" => {
            let inst = ctx.install.context(tr!("setup.no_install_chosen"))?;
            let kind = ctx.kind.context(tr!("setup.unknown_layer_kind"))?;
            let args = kind
                .nv_profile
                .clone()
                .filter(|a| a.len() == 1)
                .context(tr!("setup.this_layer_s_command_needs_arguments_2"))?;
            let exe = ctx.root.resolve(&inst.exe);
            let code = shell_run(&exe.display().to_string(), &args[0], exe.parent(), true)?;
            match code {
                0 => Ok(tr!("setup.nvidia_shader_cache_profile_applied").to_string()),
                3 => Ok(tr!("setup.nothing_to_do_on_this_pc").to_string()),
                _ => bail!(tr!(
                    "setup.the_nvidia_profile_was_not_applied_code",
                    code = code
                )),
            }
        }
        "gpupref" => {
            let inst = ctx.install.context(tr!("setup.no_install_chosen"))?;
            let exe = ctx.root.resolve(&inst.exe);
            let facts = read_facts(Some(&exe), &[]);
            let value = high_performance_value(facts.gpu_pref.as_deref().unwrap_or(""));
            let mut cmd = Command::new("reg.exe");
            cmd.args([
                "add",
                r"HKCU\Software\Microsoft\DirectX\UserGpuPreferences",
                "/v",
                &exe.display().to_string(),
                "/t",
                "REG_SZ",
                "/d",
                &value,
                "/f",
            ]);
            if !hidden(&mut cmd).status()?.success() {
                bail!(tr!("setup.windows_refused_the_gpu_preference"));
            }
            Ok(tr!(
                "setup.now_runs_on_the_high_performance",
                a0 = exe.file_name().unwrap_or_default().to_string_lossy()
            ))
        }
        other => bail!(tr!("setup.the_launcher_has_no_fix_for", other = other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn driver_versions() {
        assert_eq!(nvidia_version("32.0.15.7216"), Some((572, 16)));
        assert_eq!(nvidia_version("32.0.16.1062"), Some((610, 62)));
        assert_eq!(nvidia_version("bad"), None);
    }

    #[test]
    fn pagefiles() {
        let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(parse_pagefile(&v(&["?:\\pagefile.sys"])), Pagefile::Managed);
        assert_eq!(
            parse_pagefile(&v(&["C:\\pagefile.sys 0 0"])),
            Pagefile::Managed
        );
        assert_eq!(parse_pagefile(&v(&["C:\\pagefile.sys"])), Pagefile::Managed);
        assert_eq!(
            parse_pagefile(&v(&[
                "C:\\pagefile.sys 4096 8192",
                "D:\\page file.sys 1024 2048"
            ])),
            Pagefile::Custom(10240)
        );
        assert_eq!(parse_pagefile(&v(&[])), Pagefile::None);
        assert_eq!(parse_pagefile(&v(&[""])), Pagefile::None);
    }

    #[test]
    fn gpu_preference_values() {
        assert!(is_high_performance(
            "SwapEffectUpgradeEnable=1;GpuPreference=2;"
        ));
        assert!(!is_high_performance("GpuPreference=1;"));
        assert_eq!(
            high_performance_value("GpuPreference=1;SwapEffectUpgradeEnable=1;"),
            "GpuPreference=2;SwapEffectUpgradeEnable=1;"
        );
        assert_eq!(high_performance_value(""), "GpuPreference=2;");
    }

    #[test]
    fn before_play_defaults() {
        let mut m = std::collections::BTreeMap::new();
        assert!(before_play(&m, "gamefiles"));
        assert!(
            !before_play(&m, "pagefile"),
            "admin checks are off by default"
        );
        assert!(!before_play(&m, "nvprofile"));
        assert!(!before_play(&m, "hags"));
        m.insert("pagefile".into(), true);
        m.insert("memory".into(), false);
        assert!(before_play(&m, "pagefile"));
        assert!(!before_play(&m, "memory"));
        assert!(checks().into_iter().filter(|c| c.admin).count() == 3);
    }

    fn root(dir: &Path) -> Root {
        Root {
            exe_dir: dir.into(),
            root: dir.into(),
            portable: true,
        }
    }

    #[test]
    fn game_files() {
        let t = tempfile::tempdir().unwrap();
        let g = t.path();
        assert_eq!(
            check_game_files(Path::new(""), "g.exe").status,
            Status::Info
        );
        assert_eq!(check_game_files(g, "g.exe").status, Status::Bad);
        fs::write(g.join("g.exe"), b"MZxx").unwrap();
        let c = check_game_files(g, "g.exe");
        assert_eq!(c.status, Status::Bad);
        assert!(c.detail.contains("appdata0.rpf"));
        fs::write(g.join("appdata0.rpf"), b"").unwrap();
        fs::create_dir_all(g.join(r"data\ttdb\graphics")).unwrap();
        fs::write(g.join(r"data\ttdb\graphics\ttdb_graphics.ttpf"), b"").unwrap();
        assert_eq!(check_game_files(g, "g.exe").status, Status::Ok);
    }

    #[test]
    fn shader_folder() {
        let t = tempfile::tempdir().unwrap();
        let r = root(t.path());
        let mut inst = Install {
            kind: "vodka".into(),
            exe: "vodka.exe".into(),
            ..Default::default()
        };
        assert_eq!(check_shader_replace(&inst, &r, true).status, Status::Warn);
        assert_eq!(check_shader_replace(&inst, &r, false).status, Status::Ok);
        let sr = t.path().join("sr");
        fs::create_dir_all(&sr).unwrap();
        inst.shader_replace = sr.display().to_string();
        assert_eq!(check_shader_replace(&inst, &r, true).status, Status::Bad, "empty");
        fs::write(sr.join("1d7b30217b395cd8.vertex.dxil"), b"").unwrap();
        assert_eq!(check_shader_replace(&inst, &r, true).status, Status::Ok);
        // Another copy's shaders may be another version's; a layer that needs none may take any.
        inst.exe = "other\\vodka.exe".into();
        assert_eq!(check_shader_replace(&inst, &r, true).status, Status::Warn);
        assert_eq!(check_shader_replace(&inst, &r, false).status, Status::Ok);
        let near = |dir: &str, exe: &str| beside_layer(Path::new(dir), Path::new(exe));
        assert!(near(r"D:\V\target\shader-replace", r"d:\v\target\x86_64-pc-windows-msvc\release\vodka.exe"));
        assert!(near(r"D:\V\bin\shader-replace", r"D:\V\bin\larp.exe"));
        assert!(!near(r"D:\V-0.9.0\target\shader-replace", r"D:\V-0.8.1\target\release\vodka.exe"));
        inst.exe = "vodka.exe".into();
        fs::write(sr.join(".shader-pack-version"), b"1").unwrap();
        assert_eq!(
            check_shader_replace(&inst, &r, true).status,
            Status::Bad,
            "a Victory pack"
        );
    }

    #[test]
    fn dlss5_rows_only_once_set_up_and_one_model() {
        let t = tempfile::tempdir().unwrap();
        let r = root(t.path());
        let exe_dir = t.path().join("layer");
        fs::create_dir_all(&exe_dir).unwrap();
        let inst = Install {
            kind: "vodka".into(),
            exe: exe_dir.join("vodka.exe").display().to_string(),
            ..Default::default()
        };
        let rt = runtimes();
        let ids = |v: &[FileResult]| v.iter().map(|f| f.component.clone()).collect::<Vec<_>>();
        assert!(
            !ids(&check_files(&inst, &r, &rt, None))
                .iter()
                .any(|i| i.contains("DLSS5"))
        );
        fs::create_dir_all(exe_dir.join("dlss5")).unwrap();
        let rows = ids(&check_files(&inst, &r, &rt, None));
        assert!(
            rows.contains(&"DLSS5Runtime".to_string())
                && rows.contains(&"ReShadeAddon".to_string())
        );
        assert_eq!(
            rows.iter().filter(|i| i.starts_with("DLSS5Model")).count(),
            1
        );
        // A model of the RTX 20-40 build's size shows that build, not the RTX 50 one as missing.
        let f = fs::File::create(exe_dir.join("dlss5").join("nvngx_dlssnr.dll")).unwrap();
        f.set_len(165_830_144).unwrap();
        let res = check_files(&inst, &r, &rt, None);
        let m = res
            .iter()
            .find(|f| f.component.starts_with("DLSS5Model"))
            .unwrap();
        assert_eq!(
            (m.component.as_str(), m.status),
            ("DLSS5ModelRTX20to40", Status::Ok)
        );
        assert_eq!(m.script, "Get-DLSS5.cmd");
    }

    #[test]
    fn install_files() {
        let t = tempfile::tempdir().unwrap();
        let r = root(t.path());
        let exe_dir = t.path().join("layer");
        fs::create_dir_all(exe_dir.join("D3D12")).unwrap();
        fs::write(exe_dir.join("vodka.exe"), b"").unwrap();
        let inst = Install {
            kind: "vodka".into(),
            exe: exe_dir.join("vodka.exe").display().to_string(),
            ..Default::default()
        };
        let rt = Runtimes {
            components: vec![
                Component {
                    id: "D3D12".into(),
                    label: "SDK".into(),
                    folder: "D3D12".into(),
                    required: true,
                    kinds: vec![],
                    files: vec![RtFile {
                        name: "D3D12Core.dll".into(),
                        sha256: crate::util::hex(&<sha2::Sha256 as sha2::Digest>::digest(b"right")),
                        size: None,
                    }],
                    check: vec!["D3D12Core.dll".into()],
                    ..Default::default()
                },
                Component {
                    id: "SDL3".into(),
                    label: "SDL".into(),
                    folder: "".into(),
                    install_field: Some("sdlPath".into()),
                    kinds: vec!["vodka".into()],
                    check: vec!["SDL3.dll".into()],
                    ..Default::default()
                },
                Component {
                    id: "XeSS".into(),
                    label: "XeSS".into(),
                    folder: "xess".into(),
                    kinds: vec!["larp".into()],
                    check: vec!["x.dll".into()],
                    ..Default::default()
                },
            ],
        };
        let res = check_files(&inst, &r, &rt, None);
        assert_eq!(res.len(), 2, "components of other kinds are left out");
        assert_eq!(res[0].status, Status::Bad, "required and missing");
        assert_eq!(res[0].script, "Get-D3D12.cmd");
        assert_eq!(res[1].status, Status::Info, "optional and missing");
        fs::write(exe_dir.join(r"D3D12\D3D12Core.dll"), b"other").unwrap();
        assert_eq!(
            check_files(&inst, &r, &rt, None)[0].status,
            Status::Info,
            "another version"
        );
        fs::write(exe_dir.join(r"D3D12\D3D12Core.dll"), b"right").unwrap();
        assert_eq!(check_files(&inst, &r, &rt, None)[0].status, Status::Ok);
        // SDL3 taken from the install's SDL folder when set.
        let sdl = t.path().join("sdl");
        fs::create_dir_all(&sdl).unwrap();
        fs::write(sdl.join("SDL3.dll"), b"x").unwrap();
        let inst2 = Install {
            sdl_path: sdl.display().to_string(),
            ..inst.clone()
        };
        assert_eq!(check_files(&inst2, &r, &rt, None)[1].status, Status::Ok);
    }

    #[test]
    fn shipped_runtimes_list() {
        let rt = runtimes();
        let ids: Vec<&str> = rt.components.iter().map(|c| c.id.as_str()).collect();
        for id in ["D3D12", "DLSS", "Streamline", "SDL3", "FSR", "XeSS", "MFG"] {
            assert!(ids.contains(&id), "{id}");
        }
        assert!(
            rt.components
                .iter()
                .all(|c| c.check.iter().all(|n| c.files.iter().any(|f| &f.name == n)))
        );
        assert!(
            rt.components
                .iter()
                .filter(|c| c.required)
                .all(|c| c.library == "d3d12")
        );
    }

    /// The command a fix runs as administrator survives both PowerShell layers: spaces, quotes
    /// and a registry-style path (run here without the UAC prompt).
    #[test]
    fn a_fix_script_reaches_the_second_powershell_intact() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("Session Manager it's.txt");
        let script = format!(
            "Set-Content -LiteralPath '{}' -Value 'HKLM:\\SYSTEM\\Session Manager x 0 0'",
            f.display().to_string().replace('\'', "''")
        );
        run_powershell_as(&script, false).unwrap();
        let got = fs::read_to_string(&f).unwrap();
        assert_eq!(got.trim(), "HKLM:\\SYSTEM\\Session Manager x 0 0");
        assert!(run_powershell_as("exit 3", false).is_err());
    }

    /// The real PC, with its folders under VD_REAL_DIR (reads only). Prints what the checks say.
    #[test]
    fn this_pc() {
        let Some(base) = std::env::var_os("VD_REAL_DIR") else {
            return;
        };
        let at = |p: &str| Path::new(&base).join(p).display().to_string();
        let t = tempfile::tempdir().unwrap();
        let r = root(t.path());
        let inst = Install {
            kind: "vodka".into(),
            exe: at(r"vodka-v0.7.0\target\release\vodka.exe"),
            cache_dir: at("vodka-v0.5.5-cache"),
            shader_replace: at(r"vodka-v0.7.0\target\shader-replace"),
            dlss_path: at(r"dlss-310.9.16\bin\x64"),
            ..Default::default()
        };
        let ids: Vec<String> = checks()
            .iter()
            .filter(|c| c.id != "nvprofile")
            .map(|c| c.id.to_string())
            .collect();
        let ctx = Ctx {
            root: &r,
            install: Some(&inst),
            kind: None,
            game_dir: at("Game").into(),
            game_exe_name: "game_scarlett_master.exe".into(),
        };
        for c in run(&ids, &ctx) {
            eprintln!("{:<10} {:?} {}", c.id, c.status, c.detail);
        }
        for f in check_files(&inst, &r, &runtimes(), None) {
            eprintln!("{:<10} {:?} {}", f.component, f.status, f.detail);
        }
    }
}
