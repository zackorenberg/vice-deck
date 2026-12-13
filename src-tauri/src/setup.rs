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
            admin: CHECKS.iter().any(|c| c.id == id && c.admin),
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

pub const CHECKS: &[CheckInfo] = &[
    CheckInfo {
        id: "gpu",
        title: "Graphics card",
        about: "Which card the game will use, and its video memory.",
        admin: false,
    },
    CheckInfo {
        id: "driver",
        title: "NVIDIA driver",
        about: "Older drivers reset more and lack DLSS 4 / Frame Generation.",
        admin: false,
    },
    CheckInfo {
        id: "pagefile",
        title: "Windows pagefile",
        about: "Too small or off: crashes with os error 1455. The fix needs administrator rights and a restart.",
        admin: true,
    },
    CheckInfo {
        id: "nvprofile",
        title: "NVIDIA shader cache profile",
        about: "The driver's 512 MB default shader heap causes 0x887A0005 device resets. Checked by the layer itself; setting it needs administrator rights.",
        admin: true,
    },
    CheckInfo {
        id: "gpupref",
        title: "GPU used by the layer",
        about: "On PCs with two GPUs, Windows may pick the integrated one.",
        admin: false,
    },
    CheckInfo {
        id: "hags",
        title: "Hardware-accelerated GPU scheduling",
        about: "Needed for DLSS Frame Generation. The fix needs administrator rights and a restart.",
        admin: true,
    },
    CheckInfo {
        id: "gamefiles",
        title: "Game files",
        about: "The files the game checks at start.",
        admin: false,
    },
    CheckInfo {
        id: "shaders",
        title: "Shader replacements",
        about: "A shader-replace folder from another fork gives missing pipelines and a black world.",
        admin: false,
    },
    CheckInfo {
        id: "remappers",
        title: "Controller remappers",
        about: "DS4Windows, reWASD and others can swap or double buttons.",
        admin: false,
    },
    CheckInfo {
        id: "overlays",
        title: "Overlays",
        about: "RivaTuner / Afterburner overlays can crash Frame Generation.",
        admin: false,
    },
    CheckInfo {
        id: "memory",
        title: "Memory and disk",
        about: "RAM, and free space on the shader cache drive.",
        admin: false,
    },
    CheckInfo {
        id: "dlss5",
        title: "DLSS 5",
        about: "When DLSS 5 is set up (Get-DLSS5.cmd): its files are in dlss5\\ beside the layer, and the model fits the card.",
        admin: false,
    },
    CheckInfo {
        id: "files",
        title: "Install files",
        about: "Agility SDK, DLSS, Streamline, FSR, XeSS and SDL3 beside the layer, checked by SHA-256.",
        admin: false,
    },
];

/// Whether a check runs before Play: the user's choice, else on unless it needs admin rights.
pub fn before_play(choices: &std::collections::BTreeMap<String, bool>, id: &str) -> bool {
    choices
        .get(id)
        .copied()
        .unwrap_or_else(|| CHECKS.iter().any(|c| c.id == id && !c.admin))
}

// ---------------------------------------------------------------------------------------------
// Facts about the PC

#[derive(Clone, Debug, Default, Deserialize)]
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
    static NAME: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    NAME.get_or_init(|| read_facts(None, &[]).main_gpu().map(|g| g.name.clone()))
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
    let title = "Game files";
    if game_dir.as_os_str().is_empty() {
        return Check::new(
            "gamefiles",
            title,
            Status::Info,
            "Set the game folder under Paths first.",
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
            format!(
                "{exe_name} is missing or not a program in {}.",
                game_dir.display()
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
            "The files the game checks at start are there.",
        )
    } else {
        Check::new(
            "gamefiles",
            title,
            Status::Bad,
            format!("Missing: {}. Re-copy the game dump.", missing.join(", ")),
        )
    }
}

pub fn check_shader_replace(inst: &Install, root: &Root) -> Check {
    let title = "Shader replacements";
    if inst.shader_replace.trim().is_empty() {
        let note = if inst.kind == "vodka" {
            "No shader-replace folder is set for this install. A VODKA release keeps one beside vodka.exe; a source build needs <repo>\\target\\shader-replace."
        } else {
            "None set (larp needs none)."
        };
        let status = if inst.kind == "vodka" {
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
            format!("Folder not found: {}", dir.display()),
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
            "Holds a Victory / ReVictory shader pack (.shader-pack-version). Packs from other forks use another layout: missing pipelines and a black 3D world. Use the shader-replace folder of this layer's own release.",
        );
    }
    if names.is_empty() {
        return Check::new(
            "shaders",
            title,
            Status::Bad,
            "The folder is empty. Re-extract shader-replace from the layer's release, or build the shaders.",
        );
    }
    Check::new(
        "shaders",
        title,
        Status::Ok,
        format!("{} files in {}.", names.len(), dir.display()),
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
        "DLSS" | "DLSSRR" => "Get-DLSS.cmd",
        "Streamline" => "Get-Streamline.cmd",
        "MFG" => "Get-MFG-Unlocker.cmd",
        "FSR" => "Get-FSR.cmd",
        "XeSS" => "Get-XeSS.cmd",
        "SDL3" => "Get-SDL3.cmd",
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
}

fn install_field<'a>(inst: &'a Install, field: &str) -> &'a str {
    match field {
        "dlssPath" => &inst.dlss_path,
        "streamlineDir" => &inst.streamline_dir,
        "sdlPath" => &inst.sdl_path,
        _ => "",
    }
}

/// Every runtime component of the install's kind: present, the published file (by SHA-256),
/// another version, or missing.
pub fn check_files(inst: &Install, root: &Root, rt: &Runtimes) -> Vec<FileResult> {
    let exe = root.resolve(&inst.exe);
    let exe_dir = exe.parent().unwrap_or(Path::new(".")).to_path_buf();
    let mut out = vec![];
    for c in rt
        .components
        .iter()
        .filter(|c| c.kinds.is_empty() || c.kinds.contains(&inst.kind))
        .filter(|c| !c.opt_in || exe_dir.join(crate::dlss5::DIR).is_dir())
    {
        let set = c
            .install_field
            .as_deref()
            .map(|f| install_field(inst, f))
            .unwrap_or("");
        let folder = if !set.trim().is_empty() {
            root.resolve(set)
        } else if c.folder.is_empty() {
            exe_dir.clone()
        } else {
            exe_dir.join(&c.folder)
        };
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
                    format!(
                        "Missing from {}. {} Get it with {script}.",
                        folder.display(),
                        c.purpose
                    ),
                )
            } else {
                (
                    Status::Info,
                    format!(
                        "Not installed. {} Get it with {script} if you use it.",
                        c.purpose
                    ),
                )
            }
        } else if !missing.is_empty() {
            (
                Status::Warn,
                format!(
                    "Incomplete in {}: {} missing. Run {script} again.",
                    folder.display(),
                    missing.join(", ")
                ),
            )
        } else if !different.is_empty() {
            (
                Status::Info,
                format!(
                    "Present in {}, but {} differ from {} (another version). That's fine if it works.",
                    folder.display(),
                    different.join(", "),
                    c.label
                ),
            )
        } else {
            (Status::Ok, format!("Verified in {}.", folder.display()))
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
pub fn files_check(inst: &Install, root: &Root) -> Check {
    let r = check_files(inst, root, &runtimes());
    let bad: Vec<&FileResult> = r.iter().filter(|f| f.status == Status::Bad).collect();
    let warn: Vec<&FileResult> = r.iter().filter(|f| f.status == Status::Warn).collect();
    let title = "Install files";
    if !bad.is_empty() {
        let names: Vec<&str> = bad.iter().map(|f| f.label.as_str()).collect();
        return Check::new(
            "files",
            title,
            Status::Bad,
            format!(
                "Missing: {}. Tools → Check install files says how to get them.",
                names.join(", ")
            ),
        );
    }
    if !warn.is_empty() {
        let names: Vec<&str> = warn.iter().map(|f| f.label.as_str()).collect();
        return Check::new(
            "files",
            title,
            Status::Warn,
            format!("Incomplete: {}.", names.join(", ")),
        );
    }
    let ok = r.iter().filter(|f| f.status == Status::Ok).count();
    Check::new(
        "files",
        title,
        Status::Ok,
        format!("Required files present ({ok} verified by SHA-256)."),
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
    for c in CHECKS.iter().filter(|c| want(c.id)) {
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
            None => Check::new(id, "Graphics card", Status::Info, "Could not be read."),
            Some(g) => {
                let d = format!(
                    "{} · {:.0} GB video memory",
                    g.name,
                    g.vram_bytes / (1u64 << 30) as f64
                );
                match facts.vendor() {
                    "nvidia" => Check::new(id, "Graphics card", Status::Ok, d),
                    "amd" => Check::new(
                        id,
                        "Graphics card",
                        Status::Info,
                        format!("{d} · AMD support is experimental in the layers."),
                    ),
                    _ => Check::new(
                        id,
                        "Graphics card",
                        Status::Warn,
                        format!("{d} · not an NVIDIA or AMD card."),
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
                    "NVIDIA driver",
                    Status::Ok,
                    format!("Version {maj}.{min:02}."),
                )
            } else {
                Check::new(
                    id,
                    "NVIDIA driver",
                    Status::Warn,
                    format!(
                        "Version {maj}.{min:02}, older than {}.{:02}: update it for DLSS 4 / Frame Generation and fewer driver resets.",
                        MIN_NVIDIA_DRIVER.0, MIN_NVIDIA_DRIVER.1
                    ),
                )
            }
        }
        "pagefile" => {
            let title = "Windows pagefile";
            let ram_mb = (facts.ram_bytes / 1048576.0) as u64;
            let wanted = (36 * 1024u64).saturating_sub(ram_mb).max(16 * 1024);
            match parse_pagefile(&facts.paging_files) {
                _ if facts.ram_bytes == 0.0 => Check::new(id, title, Status::Info, "Could not be read."),
                Pagefile::Managed => {
                    let sys = drives.first().cloned().unwrap_or_else(|| "C".into());
                    match facts.free.get(&sys).map(|b| b / (1u64 << 30) as f64) {
                        Some(free) if free < 20.0 => Check::new(id, title, Status::Warn, format!(
                            "System managed, but only {free:.1} GB free on {sys}: Windows needs about 20 GB free to grow it, or the game can crash with os error 1455."
                        )),
                        _ => Check::new(id, title, Status::Ok, "System managed: Windows grows it when the game needs more."),
                    }
                }
                Pagefile::Custom(mb) if mb >= wanted => Check::new(id, title, Status::Ok, format!("Fixed, up to {} GB.", mb / 1024)),
                Pagefile::Custom(mb) => Check::new(id, title, Status::Bad, format!(
                    "Fixed and small (up to {} GB). The game and the shader compiler can crash with os error 1455 / 0xC0000409.", mb / 1024
                )).fix("Set to System Managed", true),
                Pagefile::None => Check::new(id, title, Status::Bad, "Turned off: crashes with os error 1455 are likely.").fix("Set to System Managed", true),
            }
        }
        "nvprofile" => {
            let title = "NVIDIA shader cache profile";
            let (exe, kind) = (exe?, ctx.kind?);
            if !nvidia || !exe.is_file() {
                return None;
            }
            let Some(args) = kind.nv_profile.as_ref().filter(|a| a.len() == 1) else {
                return Some(Check::new(
                    id,
                    title,
                    Status::Info,
                    "This layer's command needs arguments: set it with the layer's set-nvidia-shader-heap-2048.cmd.",
                ));
            };
            let mut cmd = Command::new(exe);
            cmd.args(args)
                .current_dir(exe.parent().unwrap_or(Path::new(".")));
            match hidden(&mut cmd).status().ok().and_then(|s| s.code()) {
                Some(0) => Check::new(
                    id,
                    title,
                    Status::Ok,
                    "The driver's shader heap is raised for this layer.",
                ),
                Some(2) => Check::new(
                    id,
                    title,
                    Status::Warn,
                    "At the driver's 512 MB default: 8 GB cards can hit 0x887A0005 device resets.",
                )
                .fix("Apply NVIDIA profile", false),
                Some(3) => Check::new(id, title, Status::Info, "Nothing to do on this PC."),
                _ => Check::new(id, title, Status::Info, "Could not be checked."),
            }
        }
        "gpupref" => {
            let title = "GPU used by the layer";
            let exe = exe?;
            if facts.gpus.len() < 2 {
                return None;
            }
            if facts.gpu_pref.as_deref().is_some_and(is_high_performance) {
                Check::new(id, title, Status::Ok, "Set to High performance.")
            } else {
                Check::new(id, title, Status::Warn, format!(
                    "This PC has {} GPUs and {} isn't set to High performance: Windows may run it on the integrated one.",
                    facts.gpus.len(), exe.file_name()?.to_string_lossy()
                )).fix("Use High performance GPU", false)
            }
        }
        "hags" => {
            if !nvidia {
                return None;
            }
            let title = "Hardware-accelerated GPU scheduling";
            match facts.hags {
                Some(2) => Check::new(
                    id,
                    title,
                    Status::Ok,
                    "On (needed for DLSS Frame Generation).",
                ),
                Some(1) => Check::new(
                    id,
                    title,
                    Status::Warn,
                    "Off: DLSS Frame Generation can't run.",
                )
                .fix("Turn on", true),
                _ => Check::new(id, title, Status::Info, "Could not be read."),
            }
        }
        "gamefiles" => check_game_files(&ctx.game_dir, &ctx.game_exe_name),
        "shaders" => check_shader_replace(ctx.install?, ctx.root),
        "remappers" => {
            let found = running_of(REMAPPERS, procs);
            if found.is_empty() {
                Check::new(id, "Controller remappers", Status::Ok, "None running.")
            } else {
                Check::new(
                    id,
                    "Controller remappers",
                    Status::Warn,
                    format!(
                        "{} running: it can swap triggers and bumpers or send each button twice. Close it while playing.",
                        found.join(", ")
                    ),
                )
            }
        }
        "overlays" => {
            let found = running_of(OVERLAYS, procs);
            if found.is_empty() {
                Check::new(id, "Overlays", Status::Ok, "None running.")
            } else {
                Check::new(
                    id,
                    "Overlays",
                    Status::Warn,
                    format!(
                        "{} running: its overlay can crash Frame Generation or cost frames.",
                        found.join(", ")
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
                    notes.push(format!("{ram:.0} GB RAM: 16 GB or more is needed."));
                } else {
                    notes.push(format!("{ram:.0} GB RAM."));
                }
            }
            if let Some(d) = ctx
                .install
                .and_then(|i| drive_of(&ctx.root.resolve(&i.cache_dir)))
            {
                if let Some(free) = facts.free.get(&d).map(|b| b / (1u64 << 30) as f64) {
                    if free < 20.0 {
                        status = Status::Warn;
                        notes.push(format!("Only {free:.0} GB free on {d}: (the shader cache drive): keep 20 GB free."));
                    } else {
                        notes.push(format!(
                            "{free:.0} GB free on {d}: (the shader cache drive)."
                        ));
                    }
                }
            }
            if notes.is_empty() {
                Check::new(id, "Memory and disk", Status::Info, "Could not be read.")
            } else {
                Check::new(id, "Memory and disk", status, notes.join(" "))
            }
        }
        "files" => files_check(ctx.install?, ctx.root),
        "dlss5" => {
            let title = "DLSS 5";
            let exe = exe?;
            let st = crate::dlss5::status(exe);
            if !st.exists {
                Check::new(
                    id,
                    title,
                    Status::Info,
                    "Not set up (experimental). Get it with scripts\\Get-DLSS5.cmd, then turn on DLSS 5 in the launch options.",
                )
            } else if !st.ready {
                Check::new(
                    id,
                    title,
                    Status::Warn,
                    format!(
                        "{} is missing {}. Run scripts\\Get-DLSS5.cmd again; until then DLSS 5 can't be turned on.",
                        st.folder,
                        st.missing.join(", ")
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
                        format!(
                            "Files ready, but the DLSS 5 model asks for NVIDIA driver {}.{:02} or newer and this PC has {maj}.{min:02}: it may not start until the driver is updated.",
                            DLSS5_MIN_DRIVER.0, DLSS5_MIN_DRIVER.1
                        ),
                    ));
                }
                match (crate::dlss5::gpu_tier(&gpu), st.model.as_str()) {
                    (None, _) => Check::new(
                        id,
                        title,
                        Status::Warn,
                        format!(
                            "{} has no DLSS 5: it needs an NVIDIA RTX card.",
                            if gpu.is_empty() { "This PC" } else { &gpu }
                        ),
                    ),
                    (Some("RTX20-40"), "RTX50") => Check::new(
                        id,
                        title,
                        Status::Bad,
                        format!(
                            "The model in {} is NVIDIA's RTX 50 build, which doesn't run on {gpu}. Get the RTX 20/30/40 build: Get-DLSS5.cmd \"<folder>\" RTX20-40.",
                            st.folder
                        ),
                    ),
                    (Some("RTX50"), "RTX20-40") => Check::new(
                        id,
                        title,
                        Status::Info,
                        format!(
                            "Ready, with the patched RTX 20/30/40 model. NVIDIA's own build is the one made for {gpu}: Get-DLSS5.cmd \"<folder>\" RTX50."
                        ),
                    ),
                    (_, "other") => Check::new(
                        id,
                        title,
                        Status::Info,
                        format!("Ready, with {}.", st.model_label),
                    ),
                    _ => Check::new(
                        id,
                        title,
                        Status::Ok,
                        format!(
                            "Ready in {} ({}). Turn it on in the launch options and choose DLSS as the upscaler in the game.",
                            st.folder, st.model_label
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
    let outer = format!(
        "$p = Start-Process powershell.exe -Verb RunAs -Wait -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile','-NonInteractive','-Command',\"{}\"; exit $p.ExitCode",
        script.replace('"', "`\"")
    );
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", &outer]);
    let st = hidden(&mut cmd).status().context("starting PowerShell")?;
    if !st.success() {
        bail!("Not applied: the administrator prompt was declined or the change failed.");
    }
    Ok(())
}

pub fn apply(id: &str, ctx: &Ctx) -> Result<String> {
    match id {
        "pagefile" => {
            let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
            elevated(&format!(
                "Set-ItemProperty -Path 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Memory Management' -Name PagingFiles -Type MultiString -Value '{drive}\\pagefile.sys 0 0'"
            ))?;
            Ok("Pagefile set to System Managed. Restart Windows for it to take effect.".into())
        }
        "hags" => {
            elevated(
                "Set-ItemProperty -Path 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\GraphicsDrivers' -Name HwSchMode -Type DWord -Value 2",
            )?;
            Ok("Hardware-accelerated GPU scheduling turned on. Restart Windows for it to take effect.".into())
        }
        "nvprofile" => {
            let inst = ctx.install.context("No install chosen.")?;
            let kind = ctx.kind.context("Unknown layer kind.")?;
            let args = kind
                .nv_profile
                .clone()
                .filter(|a| a.len() == 1)
                .context("This layer's command needs arguments.")?;
            let exe = ctx.root.resolve(&inst.exe);
            let mut cmd = Command::new("powershell.exe");
            cmd.args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &format!(
                    "$p = Start-Process -FilePath '{}' -ArgumentList '{}' -WorkingDirectory '{}' -Verb RunAs -Wait -PassThru -WindowStyle Hidden; exit $p.ExitCode",
                    exe.display().to_string().replace('\'', "''"),
                    args[0],
                    exe.parent().unwrap_or(Path::new(".")).display().to_string().replace('\'', "''")
                ),
            ]);
            match hidden(&mut cmd).status()?.code() {
                Some(0) => Ok("NVIDIA shader cache profile applied.".into()),
                _ => bail!(
                    "The NVIDIA profile was not applied (the administrator prompt was declined or it failed)."
                ),
            }
        }
        "gpupref" => {
            let inst = ctx.install.context("No install chosen.")?;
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
                bail!("Windows refused the GPU preference.");
            }
            Ok(format!(
                "{} now runs on the High performance GPU.",
                exe.file_name().unwrap_or_default().to_string_lossy()
            ))
        }
        other => bail!("The launcher has no fix for {other}."),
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
        assert!(CHECKS.iter().filter(|c| c.admin).count() == 3);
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
            ..Default::default()
        };
        assert_eq!(check_shader_replace(&inst, &r).status, Status::Warn);
        let sr = t.path().join("sr");
        fs::create_dir_all(&sr).unwrap();
        inst.shader_replace = sr.display().to_string();
        assert_eq!(check_shader_replace(&inst, &r).status, Status::Bad, "empty");
        fs::write(sr.join("1d7b30217b395cd8.vertex.dxil"), b"").unwrap();
        assert_eq!(check_shader_replace(&inst, &r).status, Status::Ok);
        fs::write(sr.join(".shader-pack-version"), b"1").unwrap();
        assert_eq!(
            check_shader_replace(&inst, &r).status,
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
            !ids(&check_files(&inst, &r, &rt))
                .iter()
                .any(|i| i.contains("DLSS5"))
        );
        fs::create_dir_all(exe_dir.join("dlss5")).unwrap();
        let rows = ids(&check_files(&inst, &r, &rt));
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
        let res = check_files(&inst, &r, &rt);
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
        let res = check_files(&inst, &r, &rt);
        assert_eq!(res.len(), 2, "components of other kinds are left out");
        assert_eq!(res[0].status, Status::Bad, "required and missing");
        assert_eq!(res[0].script, "Get-D3D12.cmd");
        assert_eq!(res[1].status, Status::Info, "optional and missing");
        fs::write(exe_dir.join(r"D3D12\D3D12Core.dll"), b"other").unwrap();
        assert_eq!(
            check_files(&inst, &r, &rt)[0].status,
            Status::Info,
            "another version"
        );
        fs::write(exe_dir.join(r"D3D12\D3D12Core.dll"), b"right").unwrap();
        assert_eq!(check_files(&inst, &r, &rt)[0].status, Status::Ok);
        // SDL3 taken from the install's SDL folder when set.
        let sdl = t.path().join("sdl");
        fs::create_dir_all(&sdl).unwrap();
        fs::write(sdl.join("SDL3.dll"), b"x").unwrap();
        let inst2 = Install {
            sdl_path: sdl.display().to_string(),
            ..inst.clone()
        };
        assert_eq!(check_files(&inst2, &r, &rt)[1].status, Status::Ok);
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
                .all(|c| c.id == "D3D12")
        );
    }

    /// The real PC (reads only). Prints what the checks say.
    #[test]
    fn this_pc() {
        if !Path::new(r"D:\Games").exists() {
            return;
        }
        let t = tempfile::tempdir().unwrap();
        let r = root(t.path());
        let inst = Install {
            kind: "vodka".into(),
            exe: r"D:\Games\vodka-v0.7.0\target\release\vodka.exe".into(),
            cache_dir: r"D:\Games\vodka-v0.5.5-cache".into(),
            shader_replace: r"D:\Games\vodka-v0.7.0\target\shader-replace".into(),
            dlss_path: r"D:\Games\dlss-310.9.16\bin\x64".into(),
            ..Default::default()
        };
        let ids: Vec<String> = CHECKS
            .iter()
            .filter(|c| c.id != "nvprofile")
            .map(|c| c.id.to_string())
            .collect();
        let ctx = Ctx {
            root: &r,
            install: Some(&inst),
            kind: None,
            game_dir: r"D:\Games\Game".into(),
            game_exe_name: "game_scarlett_master.exe".into(),
        };
        for c in run(&ids, &ctx) {
            eprintln!("{:<10} {:?} {}", c.id, c.status, c.detail);
        }
        for f in check_files(&inst, &r, &runtimes()) {
            eprintln!("{:<10} {:?} {}", f.component, f.status, f.detail);
        }
    }
}
