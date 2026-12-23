//! Starting a layer (Play, Preload, tools), reading its output, and the steps after it exits.
use crate::AppState;
use crate::kinds::{Kind, Kinds};
use crate::model::{Player, PlayerPaths};
use crate::store::{Config, Install, Root};
use crate::util::{now_iso, now_stamp, under_larp_root};
use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::Serialize;
use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    Play,
    Preload,
    Translate,
    Config,
    /// A short start in the layer's own data folder, to have it write its settings.ini.
    Reference,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunInfo {
    pub pid: u32,
    pub mode: Mode,
    pub install_id: String,
    pub install_name: String,
    pub player_id: String,
    pub started: String,
    pub log: String,
    pub command: String,
    /// The Running tab reads the layer's lines as they come (log, progress, FPS). Off: the
    /// layer writes its log file and the launcher reads it when the game exits.
    pub live: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// What is counted: `shaders`, `files`, or empty for pipelines (`ProgressRule::unit`).
    pub unit: String,
    pub left: Option<u64>,
    pub done: Option<u64>,
    pub total: Option<u64>,
    pub queued: Option<u64>,
    pub complete: bool,
    pub elapsed_secs: u64,
    /// Items a minute over the last 5 minutes.
    pub rate: Option<f64>,
    pub eta_secs: Option<u64>,
    /// Frame rate the layer last reported (when "Show FPS" is on).
    pub fps: Option<f64>,
    pub frame_ms: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunEnded {
    pub mode: Mode,
    pub player_id: String,
    pub code: Option<i32>,
    pub elapsed_secs: u64,
    pub summary: String,
    pub backup: Option<String>,
    pub archived: usize,
    pub settings_changes: Vec<crate::ini::Change>,
    pub errors: Vec<crate::errors::ErrorEntry>,
    pub log: String,
    /// The layer's own crash record for this run (from crashes.log).
    pub crash: Option<String>,
    /// Shader preparation counts, for Translate / Preload.
    pub shader_summary: Option<String>,
    /// Other things seen in the output worth telling (retired replacement shaders...).
    pub notes: Vec<String>,
    /// Frame rate and what held it back, for a game run.
    pub perf: Option<crate::perf::Perf>,
    /// The layer said it made every pipeline it was asked for.
    #[serde(skip)]
    pub finished: bool,
    #[serde(skip)]
    pub shaders: crate::output::ShaderStats,
}

impl RunEnded {
    /// An end with nothing known but how it exited.
    pub fn bare(mode: Mode, code: Option<i32>) -> RunEnded {
        RunEnded {
            mode,
            player_id: String::new(),
            code,
            elapsed_secs: 0,
            summary: String::new(),
            backup: None,
            archived: 0,
            settings_changes: vec![],
            errors: vec![],
            log: String::new(),
            crash: None,
            shader_summary: None,
            notes: vec![],
            perf: None,
            finished: false,
            shaders: Default::default(),
        }
    }
}

/// The components of the Files tab that a layer is told the folder of, and their libraries.
const FILES: [(&str, &str); 6] = [
    ("DLSS", "dlss"),
    ("Streamline", "streamline"),
    ("SDL3", "sdl3"),
    ("FSR", "fsr"),
    ("XeSS", "xess"),
    ("FrameWarp", "framewarp"),
];

/// What the names of Windows' variables that a layer of this type never gets start with.
pub fn own_prefixes(kind: &Kind) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    for p in ["LARP", "VODKA"].into_iter().chain(kind.prefixes.iter().map(String::as_str)) {
        let p = format!("{}_", p.to_ascii_uppercase());
        if !v.contains(&p) {
            v.push(p);
        }
    }
    v
}

/// The environment of spec 3.2: the parent's minus every LARP_* / VODKA_* (and the kind's own
/// prefix), plus the launch's, named with the kind's prefix.
fn build_env(
    parent: impl Iterator<Item = (String, String)>,
    cfg: &Config,
    root: &Root,
    inst: &Install,
    kind: &Kind,
    data_dir: &Path,
) -> Vec<(String, String)> {
    let own = own_prefixes(kind);
    let mut env: Vec<(String, String)> = parent
        .filter(|(k, _)| {
            let u = k.to_ascii_uppercase();
            !own.iter().any(|p| u.starts_with(p))
        })
        .collect();
    let mut set = |k: &str, v: String| {
        if !v.trim().is_empty() {
            env.retain(|(ek, _)| !ek.eq_ignore_ascii_case(k));
            env.push((k.to_string(), v));
        }
    };
    let path = |role: &str| kind.path_env(role).unwrap_or_default().to_string();
    // Every name the layer has for a library's folder.
    let library = |id: &str| -> Vec<String> {
        let also = kind.libraries.get(id).map(|l| l.also_env.clone()).unwrap_or_default();
        kind.library_env(id).map(String::from).into_iter().chain(also).collect()
    };
    let mut set = |k: String, v: String| {
        if !k.is_empty() {
            set(&k, v)
        }
    };
    set(
        path("game"),
        root.resolve(&cfg.game_dir).display().to_string(),
    );
    set(
        path("cache"),
        root.resolve(&inst.cache_dir).display().to_string(),
    );
    set(path("data"), data_dir.display().to_string());
    if let Some(b) = kind.paths.get("bindings") {
        let file = b.file.as_deref().unwrap_or("bindings.ini");
        set(b.env.clone(), data_dir.join(file).display().to_string());
    }
    let opt = |s: &str| {
        if s.trim().is_empty() {
            String::new()
        } else {
            root.resolve(s).display().to_string()
        }
    };
    set(path("shaderReplace"), opt(&inst.shader_replace));
    for (id, folder) in [
        ("dlss", &inst.dlss_path),
        ("streamline", &inst.streamline_dir),
        ("sdl3", &inst.sdl_path),
    ] {
        for v in library(id) {
            set(v, opt(folder));
        }
    }
    // FSR and XeSS from the folders Get-FSR.cmd / Get-XeSS.cmd fill beside the exe.
    let exe_dir = root.resolve(&inst.exe).parent().map(Path::to_path_buf);
    for (name, folder, file) in [
        ("fsr", "fsr", "amd_fidelityfx_loader_dx12.dll"),
        ("xess", "xess", "libxess.dll"),
    ] {
        if let Some(d) = exe_dir
            .as_ref()
            .map(|d| d.join(folder))
            .filter(|d| d.join(file).is_file())
        {
            for v in library(name) {
                set(v, d.display().to_string());
            }
        }
    }
    // Folders chosen on the layer's Files tab for runtimes the layer is told about by a
    // variable.
    for (id, name) in FILES {
        if inst.file_copy.get(id).is_some_and(|c| !c.trim().is_empty()) {
            continue;
        }
        if let Some(d) = inst.file_dirs.get(id).filter(|d| !d.trim().is_empty()) {
            for v in library(name) {
                set(v, root.resolve(d).display().to_string());
            }
        }
    }
    // Shared libraries, for the ones this layer uses them for (`libraries::effective`). They win
    // over a copy beside the exe, which counts again once the library is no longer shared.
    for (name, p) in &inst.shared {
        if kind.libraries.get(name).is_some_and(|l| l.when.is_empty()) {
            for v in library(name) {
                set(v, p.display().to_string());
            }
        }
    }
    // The layer's mods folder, for a type that has to be told on every start.
    if let Some(m) = kind.mods.as_ref().filter(|m| m.always) {
        let dir = crate::mods::install_dir(&root.resolve(&inst.exe));
        set(m.dir_env.clone().unwrap_or_default(), dir.display().to_string());
    }
    // What the type sends on every start.
    for (k, v) in &kind.fixed {
        set(k.clone(), fill(v, cfg, root, inst, data_dir));
    }
    // The lines for every layer, then the layer's own (which win).
    for (k, v) in cfg.global_env_for(inst, kind.prefix()) {
        set(k, v);
    }
    for line in &inst.extra_env {
        if let Some((k, v)) = line.split_once('=') {
            set(k.trim().to_string(), v.trim().to_string());
        }
    }
    for (k, v) in &inst.found_env {
        if !v.trim().is_empty() && !inst.extra_env.iter().any(|l| l.split_once('=').is_some_and(|(x, _)| x.trim().eq_ignore_ascii_case(k))) {
            set(k.clone(), v.trim().to_string());
        }
    }
    env
}

/// A type's own value with its folders filled in.
fn fill(v: &str, cfg: &Config, root: &Root, inst: &Install, data_dir: &Path) -> String {
    let exe = root.resolve(&inst.exe);
    let game = root.resolve(&cfg.game_dir);
    let mut out = v.to_string();
    for (name, dir) in [
        ("{exeDir}", exe.parent().unwrap_or(Path::new(".")).to_path_buf()),
        ("{gameExe}", game.join(&cfg.game_exe_name)),
        ("{gameDir}", game),
        ("{cacheDir}", root.resolve(&inst.cache_dir)),
        ("{dataDir}", data_dir.to_path_buf()),
    ] {
        if out.contains(name) {
            out = out.replace(name, &dir.display().to_string());
        }
    }
    out
}

pub fn expand(template: &[String], cfg: &Config, root: &Root, console: &str) -> Vec<String> {
    let game_dir = root.resolve(&cfg.game_dir);
    let game_exe = game_dir.join(&cfg.game_exe_name);
    let mut out = vec![];
    for a in template {
        match a.as_str() {
            // Filled in by the caller (shader preparation mode, and the console when the
            // layer's preparation takes it); nothing by default.
            "{prepareArgs}" | "{prepareConsoleArgs}" => {}
            "{consoleArgs}" => {
                if !console.is_empty() {
                    out.push("--console".into());
                    out.push(console.into());
                }
            }
            _ => out.push(
                a.replace("{gameExe}", &game_exe.display().to_string())
                    .replace("{gameDir}", &game_dir.display().to_string()),
            ),
        }
    }
    out
}

/// A layer built from source: the exe sits under `target\`.
pub fn is_source_build(exe: &Path) -> bool {
    exe.components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case("target"))
}

/// Things worth a look that don't stop the install from being used.
/// The install's extra environment turns native mods off (`<offEnv>=1`): its name, if so.
pub fn mods_off_in_extra_env(inst: &Install, kind: &Kind) -> Option<String> {
    let var = kind.mods.as_ref()?.off_env.clone()?;
    inst.extra_env.iter().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim().eq_ignore_ascii_case(&var) && v.trim() == "1").then(|| var.clone())
    })
}

pub fn install_warnings(root: &Root, inst: &Install) -> Vec<String> {
    let mut v = vec![];
    if inst
        .extra_env
        .iter()
        .any(|l| l.replace(' ', "").eq_ignore_ascii_case("LARP_NO_MODS=1"))
    {
        v.push(tr!("run.extra_environment_has_larp_no_mods").to_string());
    }
    if !inst.dlss_path.trim().is_empty() && !inst.libraries.contains_key("dlss") {
        let d = root.resolve(&inst.dlss_path);
        if d.join("nvngx_dlss.dll").is_file() && !d.join("nvngx_dlssd.dll").is_file() {
            v.push(tr!("run.has_nvngx_dlss_dll_but_no", a0 = d.display()));
        }
    }
    let exe = root.resolve(&inst.exe);
    if !inst.cache_dir.trim().is_empty() && !is_source_build(&exe) {
        if let Some(r) = under_larp_root(&root.resolve(&inst.cache_dir)) {
            v.push(tr!(
                "run.cache_folder_is_inside_holds_larp",
                a0 = r.display()
            ));
        }
    }
    v
}

/// Spec 5.1 validation. Returns problems (empty = fine).
pub fn validate_install(root: &Root, kinds: &Kinds, inst: &Install) -> Vec<String> {
    let mut v = vec![];
    if inst.name.trim().is_empty() {
        v.push(tr!("run.name_is_empty").to_string());
    }
    if !kinds.kinds.contains_key(&inst.kind) {
        v.push(tr!("run.kind_is_not_in_layer_kinds", kind = inst.kind));
    }
    let exe = root.resolve(&inst.exe);
    if !exe.is_file() {
        v.push(tr!("run.executable_not_found", a0 = exe.display()));
    }
    if inst.cache_dir.trim().is_empty() {
        v.push(tr!("run.cache_folder_is_empty").to_string());
    } else {
        let c = root.resolve(&inst.cache_dir);
        if let Some(r) = under_larp_root(&c) {
            // Only a source build refuses it; release and portable layers are fine with it.
            if is_source_build(&exe) {
                v.push(tr!(
                    "run.cache_folder_is_inside_holds_larp_2",
                    a0 = r.display()
                ));
            }
        }
    }
    for (label, p) in [
        (tr!("run.shader_replace"), &inst.shader_replace),
        ("DLSS", &inst.dlss_path),
        (tr!("run.streamline"), &inst.streamline_dir),
        ("SDL", &inst.sdl_path),
    ] {
        if !p.trim().is_empty() && !root.resolve(p).exists() {
            v.push(tr!("run.folder_not_found", label = label, p = p));
        }
    }
    // A source build of VODKA must point at its shader-replace folder.
    let in_target = exe.display().to_string().contains("\\target\\");
    if inst.shader_replace.trim().is_empty()
        && kinds.kinds.get(&inst.kind).is_some_and(|k| k.needs_shader_replace(in_target))
    {
        v.push(tr!("run.a_vodka_source_build_exe_under").to_string());
    }
    for line in &inst.extra_env {
        if !line.trim().is_empty() && !line.contains('=') {
            v.push(tr!("run.extra_environment_line_without", line = line));
        }
    }
    v
}

pub struct Launch {
    pub mode: Mode,
    pub install: Install,
    pub kind: Kind,
    pub player: Player,
    pub args: Vec<String>,
    pub extra_env: Vec<(String, String)>,
    /// Minimized and quiet until the layer exits: its output goes straight to the log file.
    pub idle: bool,
    /// Told how it ended, after everything a run does at its end.
    pub ended: Option<std::sync::mpsc::Sender<RunEnded>>,
}

/// The launch options and mods of a start.
pub fn option_env(
    kind: &Kind,
    inst: &Install,
    player: &Player,
    player_mods: &Path,
    version: Option<crate::kinds::Ver>,
) -> crate::kinds::Resolved {
    let mut out = kind.resolve_options_for(&inst.options, &player.options, version);
    if let Some(m) = &kind.mods {
        match player.mods.as_str() {
            "off" => {
                if let Some(v) = &m.off_env {
                    out.env.push((v.clone(), Some("1".into())));
                }
            }
            "player" => {
                if let Some(v) = &m.dir_env {
                    out.env.push((v.clone(), Some(player_mods.display().to_string())));
                }
            }
            _ => {}
        }
    }
    out
}

/// The option key that names a ReShade profile for DLSS 5 runs (a settings profile's, or the
/// player's own choice, which wins); "none" = the install's own ReShade setup.
pub const RESHADE_KEY: &str = "reshade";

/// DLSS 5 and ReShade for a run, as one choice: the player's, else the settings profile's
/// (which `launch_parts` puts in the install's options in place of the install's own), else
/// off. `reshade` = "off", "install" (the install's ReShade setup; "none" too) or a ReShade
/// profile's id; an older `dlss5` on/off without a `reshade` counts as "install"/"off".
/// None = DLSS 5 off; Some("") = on with the install's setup; Some(id) = on with that profile.
pub fn dlss5_pick(inst: &Install, player: &Player) -> Option<String> {
    for o in [&player.options, &inst.options] {
        match o.get(RESHADE_KEY).map(|s| s.as_str()).unwrap_or("") {
            "" => {}
            "off" => return None,
            "install" | "none" => return Some(String::new()),
            id => return Some(id.to_string()),
        }
        match o.get("dlss5").map(|s| s.as_str()) {
            Some("on") => return Some(String::new()),
            Some("off") => return None,
            _ => {}
        }
    }
    None
}

pub fn reshade_profile(inst: &Install, player: &Player) -> Option<String> {
    dlss5_pick(inst, player).filter(|v| !v.is_empty())
}

/// Whether DLSS 5 is chosen on a layer that offers it, but its files aren't all there.
pub fn dlss5_not_ready(root: &Root, kind: &Kind, inst: &Install, player: &Player) -> bool {
    dlss5_pick(inst, player).is_some()
        && kind.launch_options.iter().any(|o| o.key == "dlss5")
        && !crate::dlss5::status(&root.resolve(&inst.exe)).ready
}

/// The variables DLSS 5 adds to a start (none when it's off or this type doesn't have it),
/// touching no file; the error is why Play would refuse.
pub fn dlss5_env(root: &Root, exe: &Path, kind: &Kind, inst: &Install, player: &Player, player_mods: &Path) -> Result<Vec<(String, String)>> {
    if dlss5_pick(inst, player).is_none() || !kind.launch_options.iter().any(|o| o.key == "dlss5") {
        return Ok(vec![]);
    }
    if let Some(var) = mods_off_in_extra_env(inst, kind) {
        anyhow::bail!(tr!("run.dlss_5_is_on_but_s", name = inst.name, var = var));
    }
    let mut env = crate::dlss5::look(exe, kind.library_env("dlss").unwrap_or("LARP_DLSS_PATH"), kind.mods.as_ref(), &player.mods, player_mods)?.env;
    if let Some(id) = reshade_profile(inst, player) {
        reshade_base(&mut env, &crate::reshade::dir(&root.root, &id));
    }
    Ok(env)
}

/// ReShade's settings, presets, shaders and textures come from a ReShade profile's folder.
fn reshade_base(env: &mut [(String, String)], dir: &Path) {
    for (k, v) in env.iter_mut() {
        if k == "RESHADE_BASE_PATH_OVERRIDE" {
            *v = dir.display().to_string();
        }
    }
}

/// DLSS 5 for this run: with the `dlss5` launch option on, the environment that points the layer
/// at `dlss5\` (and ReShade copied where it can't be pointed); off, earlier copies turned off.
fn dlss5_for_run(
    root: &Root,
    exe: &Path,
    kind: &Kind,
    inst: &Install,
    player: &Player,
    player_mods: &Path,
) -> Result<Vec<(String, String)>> {
    let picked = dlss5_pick(inst, player).is_some();
    // Only for a type that offers it: the others have no DLSS folder variable of their own
    // that is known to work with it.
    let on = picked && kind.launch_options.iter().any(|o| o.key == "dlss5");
    if picked && !on {
        crate::log(root, &format!("DLSS 5 is chosen, but {} doesn't have it: started without", kind.label));
    }
    let folders = vec![crate::mods::install_dir(exe), player_mods.to_path_buf()];
    let bin = root.root.join("_to_delete");
    if !on {
        if let Err(x) = crate::dlss5::sync_copies(exe, None, &folders, &bin) {
            crate::log(root, &format!("DLSS 5 off: {x:#}"));
        }
        return Ok(vec![]);
    }
    if let Some(var) = mods_off_in_extra_env(inst, kind) {
        anyhow::bail!(tr!("run.dlss_5_is_on_but_s", name = inst.name, var = var));
    }
    match crate::dlss5::park_stray_ini(exe, &root.root) {
        Ok(m) if !m.is_empty() => crate::log(
            root,
            &format!(
                "DLSS 5: an old ReShade.ini beside the exe, unused since 0.10.3, moved to {m:?}"
            ),
        ),
        Err(x) => crate::log(
            root,
            &format!("DLSS 5: old ReShade.ini beside the exe: {x:#}"),
        ),
        _ => {}
    }
    let mut plan = crate::dlss5::plan(exe, kind.library_env("dlss").unwrap_or("LARP_DLSS_PATH"), kind.mods.as_ref(), &player.mods, player_mods)?;
    crate::dlss5::sync_copies(exe, plan.copy_to.as_deref(), &folders, &bin)?;
    if let Some(id) = reshade_profile(inst, player) {
        // ReShade still loads from where it was put; its settings, presets, shaders and
        // textures come from the ReShade profile's folder.
        let addons = plan
            .copy_to
            .clone()
            .unwrap_or_else(|| crate::dlss5::reshade_dir(exe));
        let model = crate::dlss5::folder(exe).join(crate::dlss5::MODEL);
        let dir = crate::reshade::prepare(&root.root, &id, &addons, &model)?;
        reshade_base(&mut plan.env, &dir);
    }
    crate::log(root, &format!("DLSS 5 on: {:?}", plan.env));
    Ok(plan.env)
}

/// A layer's own extra arguments: `layer` before the `--` that starts the game's, `game` after
/// it. Blank entries are left out.
pub fn with_layer_args(mut args: Vec<String>, layer: &[String], game: &[String]) -> Vec<String> {
    let layer: Vec<String> = layer.iter().map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect();
    if !layer.is_empty() {
        let at = args.iter().position(|a| a == "--").unwrap_or(args.len());
        args.splice(at..at, layer);
    }
    let game: Vec<String> = game.iter().map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect();
    with_game_args(args, &game)
}

/// Splits a command line the way the layer gets it: spaces separate, double quotes group.
pub fn split_args(line: &str) -> Vec<String> {
    let (mut out, mut cur, mut quoted, mut any) = (vec![], String::new(), false, false);
    for ch in line.chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            c => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Add game arguments after the `--` that separates them from the layer's.
pub fn with_game_args(mut args: Vec<String>, game: &[String]) -> Vec<String> {
    if game.is_empty() {
        return args;
    }
    if !args.iter().any(|a| a == "--") {
        args.push("--".into());
    }
    args.extend(game.iter().cloned());
    args
}

/// What the run loop picks out of each line besides progress.
#[derive(Default)]
pub struct Scan {
    pub want_fps: bool,
    pub fps: crate::output::Fps,
    pub shaders: crate::output::ShaderStats,
    pub frames: crate::perf::Frames,
}

impl Scan {
    /// True when the frame rate changed.
    pub fn line(&mut self, l: &str) -> bool {
        if l.contains("prepared")
            || l.contains("PROGRESS")
            || l.contains("retired")
            || l.contains("CreateFeature(15)")
            || l.contains("argument")
            || l.contains("invalid value")
        {
            self.shaders.ingest(l);
        }
        self.frames.ingest(l);
        self.want_fps && self.fps.ingest(l)
    }
}

/// Everything a start's command and variables are made from.
pub struct Parts<'a> {
    pub cfg: &'a Config,
    pub root: &'a Root,
    pub kinds: &'a Kinds,
    pub inst: &'a Install,
    pub kind: &'a Kind,
    pub player: &'a Player,
    pub mode: Mode,
    pub data_dir: &'a Path,
    pub player_mods: &'a Path,
    pub version: Option<crate::kinds::Ver>,
    /// What `dlss5_for_run` returned.
    pub dlss5_env: &'a [(String, String)],
    /// The mode's own command (`tool_start`).
    pub args: &'a [String],
    pub extra_env: &'a [(String, String)],
}

/// The one place a start's arguments and variables are put together. It reads and writes no
/// file of its own beyond looking for the FSR and XeSS folders beside the exe.
pub fn assemble(
    parent: impl Iterator<Item = (String, String)>,
    p: &Parts,
) -> (Vec<String>, Vec<(String, String)>) {
    let mut env = build_env(parent, p.cfg, p.root, p.inst, p.kind, p.data_dir);
    fn put(env: &mut Vec<(String, String)>, k: String, v: Option<String>) {
        env.retain(|(ek, _)| !ek.eq_ignore_ascii_case(&k));
        if let Some(v) = v {
            env.push((k, v));
        }
    }
    // Adds to what a variable holds already (a line of the player's own).
    fn join(env: &mut Vec<(String, String)>, k: &str, by: &str, v: String) {
        let was = env.iter().find(|(ek, _)| ek.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone());
        put(env, k.to_string(), Some(was.map_or(v.clone(), |w| format!("{w}{by}{v}"))));
    }
    let cache = p.root.resolve(&p.inst.cache_dir).display().to_string();
    let mut args: Vec<String> = p.args.iter().map(|a| a.replace("{cacheDir}", &cache)).collect();
    let mut layer_args = vec![];
    let own_command = p.kind.preload.as_ref().is_some_and(|x| x.mode == "command");
    // Preparing shaders gets the same options as playing: some change the shaders.
    if matches!(p.mode, Mode::Play | Mode::Preload | Mode::Translate) {
        let options = option_env(p.kind, p.inst, p.player, p.player_mods, p.version);
        let mut opt_env = options.env;
        // Launch options always go as launch variables, never into settings.ini; an option
        // this kind doesn't list is still passed under its own prefix (another kind's name).
        opt_env.extend(p.kind.foreign_options(p.kinds, &p.inst.options, &p.player.options));
        let exe = p.root.resolve(&p.inst.exe);
        let exe_dir = exe.parent().unwrap_or(Path::new(".")).display().to_string();
        for (k, v) in opt_env {
            put(&mut env, k, v.map(|v| v.replace("{exeDir}", &exe_dir)));
        }
        for (k, v) in options.env_defaults {
            if !env.iter().any(|(ek, _)| ek.eq_ignore_ascii_case(&k)) {
                env.push((k, v.replace("{exeDir}", &exe_dir)));
            }
        }
        // A library that goes with an option (the MFG-Unlocker's file): over the option's own
        // value when both use one variable, else only where nothing names it yet.
        for (name, p2) in &p.inst.shared {
            let Some(l) = p.kind.libraries.get(name) else { continue };
            let Some((key, value)) = l.when.split_once('=') else { continue };
            if p.kind.choice(&p.inst.options, &p.player.options, key).as_deref() != Some(value) {
                continue;
            }
            let option = p.kind.launch_options.iter().find(|o| o.key == key).and_then(|o| o.env.clone());
            for v in l.env.iter().chain(&l.also_env) {
                let named = env.iter().any(|(k, _)| k.eq_ignore_ascii_case(v));
                if !named || option.as_deref() == Some(v) {
                    put(&mut env, v.clone(), Some(p2.display().to_string()));
                }
            }
        }
        for (k, v) in options.append {
            join(&mut env, &k, ",", v);
        }
        if let Some(r) = p.kind.start_rows.as_ref().filter(|_| !options.rows.is_empty()) {
            let rows: Vec<String> = options.rows.iter().map(|x| format!("{}{x}", r.force)).collect();
            join(&mut env, &r.env, &r.join, rows.join(&r.join));
        }
        // The translator is a command of its own: no DLSS 5, and no arguments for the game.
        if p.mode != Mode::Translate {
            for (k, v) in p.dlss5_env {
                put(&mut env, k.clone(), Some(v.clone()));
            }
            // So is a preload that is a command.
            if p.mode != Mode::Preload || !own_command {
                args = with_game_args(args, &options.game_args);
            }
        }
        layer_args = options.args;
    }
    // The layer's own extra arguments, for the runs that start the game.
    let starts_game = matches!(p.mode, Mode::Play | Mode::Reference)
        || (p.mode == Mode::Preload && !own_command);
    if starts_game {
        layer_args.extend(p.inst.args.iter().cloned());
        args = with_layer_args(args, &layer_args, &p.inst.game_args);
    }
    for (k, v) in p.extra_env {
        put(&mut env, k.clone(), Some(v.clone()));
    }
    (args, env)
}

/// The mode, command and extra variables of one of the layer's tools: `play`, `reference`,
/// `preload`, `preload:<variant>`, `translate:<mode>` or `config`. `takes_console`: the
/// layer's translate command accepts `--console`.
pub fn tool_start(
    kind: &Kind,
    cfg: &Config,
    root: &Root,
    console: &str,
    tool: &str,
    takes_console: bool,
) -> Result<(Mode, Vec<String>, Vec<(String, String)>)> {
    let no_mode = |mode: &str| {
        anyhow::anyhow!(tr!(
            "main.has_no_preparation_mode",
            label = kind.label,
            mode = mode
        ))
    };
    Ok(match tool {
        "play" => (Mode::Play, expand(&kind.play, cfg, root, console), vec![]),
        "reference" => (Mode::Reference, expand(&kind.play, cfg, root, console), vec![]),
        "config" => (Mode::Config, vec!["config".into()], vec![]),
        t if t == "preload" || t.starts_with("preload:") || t.starts_with("run:") => {
            if t.strip_prefix("run:").is_some_and(|id| !kind.prepare_commands.contains_key(id)) {
                return Err(no_mode(t));
            }
            let Some(pre) = kind.for_tool(t).preload else {
                bail!(tr!("main.this_kind_has_no_preload"));
            };
            let env = if pre.mode == "env-exit" || t.starts_with("run:") {
                pre.env.into_iter().collect()
            } else {
                vec![]
            };
            // `command`: the layer's own preparation command (Darner's `preload`, mandy's
            // `first-start`), which ends by itself.
            let template = if pre.mode == "command" && !pre.args.is_empty() {
                &pre.args
            } else {
                &kind.play
            };
            // `preload:<variant>`: the kind's extra arguments for that choice (Darner's `--all`).
            let mut args = expand(template, cfg, root, console);
            if let Some(v) = t.strip_prefix("preload:") {
                let extra = pre.variants.get(v).ok_or_else(|| no_mode(v))?;
                let at = args.iter().position(|a| a == "--").unwrap_or(args.len());
                args.splice(at..at, extra.iter().cloned());
            }
            (Mode::Preload, args, env)
        }
        "translate" | "translate:full" | "translate:balanced" | "translate:fast" => {
            let Some(template) = &kind.translate else {
                bail!(tr!("main.this_kind_cannot_translate_shaders_on"));
            };
            let mode = tool.strip_prefix("translate:").unwrap_or("full");
            let prepare = if kind.prepare_modes.is_empty() {
                vec![]
            } else {
                kind.prepare_modes.get(mode).cloned().ok_or_else(|| no_mode(mode))?
            };
            // `{prepareConsoleArgs}`: the console, only for a layer whose preparation takes
            // it (VODKA 0.8.0; older ones refuse the unknown flag).
            let template: Vec<String> = template
                .iter()
                .flat_map(|a| match a.as_str() {
                    "{prepareConsoleArgs}" if takes_console => vec!["{consoleArgs}".to_string()],
                    "{prepareConsoleArgs}" => vec![],
                    "{prepareArgs}" => prepare.clone(),
                    _ => vec![a.clone()],
                })
                .collect();
            (Mode::Translate, expand(&template, cfg, root, console), vec![])
        }
        _ => bail!(tr!("main.unknown_tool", tool = tool)),
    })
}

/// A start as one line to read or paste.
pub fn command_line(exe: &Path, args: &[String]) -> String {
    let quoted = |a: &String| if a.contains(' ') { format!("\"{a}\"") } else { a.clone() };
    format!("\"{}\" {}", exe.display(), args.iter().map(quoted).collect::<Vec<_>>().join(" "))
}

/// Prepare and start; returns at once. The waiter thread does the post-run steps and emits `run-ended`.
pub fn start(app: AppHandle, state: Arc<AppState>, l: Launch) -> Result<RunInfo> {
    let cfg = state.cfg.lock().unwrap().clone();
    let root = state.root.clone();
    {
        let run = state.run.lock().unwrap();
        if let Some(r) = run.as_ref() {
            bail!(tr!(
                "run.is_already_running_stop_it_first",
                install_name = r.install_name,
                mode = format!("{:?}", r.mode)
            ));
        }
    }
    if state.busy.try_lock().is_err() {
        bail!(tr!("run.a_save_operation_is_in_progress"));
    }
    let names = state.kinds.lock().unwrap().process_names();
    let running = crate::procs::running_layers(&names);
    if !running.is_empty() {
        bail!(tr!(
            "run.is_running_close_it_first",
            running = running.join(", ")
        ));
    }
    let problems = validate_install(&root, &state.kinds.lock().unwrap(), &l.install);
    if !problems.is_empty() {
        bail!("{}", problems.join("\n"));
    }
    let game_exe = root.resolve(&cfg.game_dir).join(&cfg.game_exe_name);
    if matches!(l.mode, Mode::Play | Mode::Preload | Mode::Reference) && !game_exe.is_file() {
        bail!(tr!(
            "run.game_executable_not_found",
            a0 = game_exe.display()
        ));
    }
    let players_root = cfg.players_root(&root);
    let pp = PlayerPaths::new(&players_root, &l.player.id);
    // The settings-list start runs in the layer's own folder and needs no player.
    if l.mode != Mode::Reference {
        pp.ensure()?;
        if let Some(r) = under_larp_root(&pp.data()) {
            bail!(tr!("run.the_player_s_data_folder_is", a0 = r.display()));
        }
    }
    let reference = l.mode == Mode::Reference;
    // The run's data folder: the player's, or for the settings-list start the layer's own.
    let run_data = if reference {
        let d = root.layer_data(&l.install);
        fs::create_dir_all(&d)?;
        d
    } else {
        pp.data()
    };
    // Before anything that reads them: the translator goes by settings.ini too.
    let prepares = matches!(l.mode, Mode::Play | Mode::Preload | Mode::Translate);
    if prepares {
        crate::settings::write_before_launch(
            &root,
            &cfg,
            &l.install,
            &l.player,
        )?;
        if l.kind.paths.contains_key("bindings") {
            ensure_bindings(&players_root, &pp)?;
        }
        let (profile, _) = crate::model::effective(&root, &cfg, &l.player);
        match crate::layerdata::write_before_launch(&root, &l.install, profile.as_ref(), &pp.data()) {
            Ok(w) if !w.is_empty() => crate::log(&root, &format!("other settings files written: {}", w.join(", "))),
            Ok(_) => {}
            Err(x) => crate::log(&root, &format!("other settings files: {x:#}")),
        }
        for n in crate::setup::copy_for_run(&l.install, &root) {
            crate::log(&root, &format!("files: {n}"));
        }
    }
    if l.mode != Mode::Config {
        for n in crate::libraries::place(&root, &cfg, &l.kind, &l.install) {
            crate::log(&root, &format!("shared libraries: {n}"));
        }
    }

    let exe = root.resolve(&l.install.exe);
    let mut dlss5_env = vec![];
    let mut version = None;
    if prepares {
        if l.player.mods == "player" {
            fs::create_dir_all(pp.mods())?;
        }
        if l.mode != Mode::Translate {
            dlss5_env = match dlss5_for_run(&root, &exe, &l.kind, &l.install, &l.player, &pp.mods()) {
                // Nobody looks at the picture while pipelines are built, so DLSS 5 that isn't
                // ready stops Play, and not hours of preparing.
                Err(x) if l.mode == Mode::Preload => {
                    crate::log(&root, &format!("{x:#} Preparing goes on without DLSS 5."));
                    vec![]
                }
                r => r?,
            };
        }
        if l.player.sync_larp_folder && l.mode == Mode::Play {
            match crate::larpdir::pull_here(&pp) {
                Ok(0) => {}
                Ok(n) => crate::log(
                    &root,
                    &format!(
                        "{n} saves made in larp's own folder archived for {}",
                        l.player.name
                    ),
                ),
                Err(x) => crate::log(&root, &format!("reading larp's own folder failed: {x:#}")),
            }
        }
        version = crate::caps::version(&root, &l.install, &l.kind);
    }
    let kinds = state.kinds.lock().unwrap().clone();
    let (args, env) = assemble(std::env::vars(), &Parts {
        cfg: &cfg,
        root: &root,
        kinds: &kinds,
        inst: &l.install,
        kind: &l.kind,
        player: &l.player,
        mode: l.mode,
        data_dir: &run_data,
        player_mods: &pp.mods(),
        version,
        dlss5_env: &dlss5_env,
        args: &l.args,
        extra_env: &l.extra_env,
    });
    if matches!(l.mode, Mode::Play | Mode::Preload) {
        for n in crate::libraries::place_beside(&root, &l.kind, &l.install, &env) {
            crate::log(&root, &format!("shared libraries: {n}"));
        }
    }
    let log_dir = if l.mode == Mode::Play {
        pp.logs()
    } else {
        root.root.join("logs").join("tools")
    };
    fs::create_dir_all(&log_dir)?;
    let tag = match l.mode {
        Mode::Play => "run",
        Mode::Preload => "preload",
        Mode::Translate => "translate",
        Mode::Config => "config",
        Mode::Reference => "settings-list",
    };
    let log_path = log_dir.join(format!("{tag}-{}.log", now_stamp()));
    prune_logs(&log_dir, tag, 20);

    let mut cmd = Command::new(&exe);
    cmd.args(&args)
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null());
    let idle = l.idle && l.mode == Mode::Play;
    if idle {
        // No reader threads and no events while playing: the layer writes the log itself.
        let f = fs::File::create(&log_path)?;
        cmd.stdout(Stdio::from(f.try_clone()?))
            .stderr(Stdio::from(f));
    } else {
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    }
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let command_line = command_line(&exe, &args);
    let started_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs().saturating_sub(5))
        .unwrap_or(0);
    let data_dir = run_data.clone();
    let want_fps = cfg.show_fps && matches!(l.mode, Mode::Play | Mode::Preload);
    // NVIDIA's shader cache before the start, to note which of its files this layer makes.
    let dx_before = crate::dxcache::dir()
        .filter(|_| l.mode != Mode::Config)
        .map(|d| {
            let s = crate::dxcache::snapshot(&d);
            (d, s)
        });
    let mut child = cmd
        .spawn()
        .with_context(|| tr!("io.starting", path = exe.display()))?;
    let info = RunInfo {
        pid: child.id(),
        mode: l.mode,
        install_id: l.install.id.clone(),
        install_name: l.install.name.clone(),
        player_id: l.player.id.clone(),
        started: now_iso(),
        log: log_path.display().to_string(),
        command: command_line.clone(),
        live: !idle,
    };
    state
        .live_log
        .store(!idle, std::sync::atomic::Ordering::Relaxed);
    *state.run.lock().unwrap() = Some(info.clone());
    crate::log(
        &root,
        &format!(
            "start {:?} {} as {}: {}",
            l.mode, l.install.name, l.player.id, command_line
        ),
    );

    if idle {
        let (inst, player, mode) = (l.install.clone(), l.player.clone(), l.mode);
        let pid = info.pid;
        let kind = l.kind.clone();
        std::thread::spawn(move || {
            let _awake = crate::procs::KeepAwake::hold();
            let started = Instant::now();
            let _ = app.emit("run-idle", true);
            show_window(&app, false);
            let gpu_stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let gpu = crate::perf::sample_gpu(pid, gpu_stop.clone());
            // Reads the log file only while the live log is on (the window restored, or the
            // Running tab's switch).
            let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
            {
                let (app, state, done, path) =
                    (app.clone(), state.clone(), done.clone(), log_path.clone());
                std::thread::spawn(move || {
                    tail_file(&app, &state, &kind, want_fps, started, &path, &done)
                });
            }
            let code = child.wait().ok().and_then(|s| s.code());
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            gpu_stop.store(true, std::sync::atomic::Ordering::Relaxed);
            let gpu = gpu.lock().unwrap().clone();
            let elapsed = started.elapsed().as_secs();
            show_window(&app, true);
            let _ = app.emit("run-idle", false);
            let _ = app.emit("run-line", tr!("run.launcher_the_game_has_exited_reading"));
            let (tail_text, scan) = read_log(&log_path, want_fps);
            *state.run.lock().unwrap() = None;
            let ended = finish(
                &state,
                mode,
                &inst,
                &player,
                code,
                elapsed,
                &tail_text,
                &log_path,
                &scan,
                pid,
                started_unix,
                &data_dir,
                &gpu,
                &dx_before,
            );
            crate::log(
                &state.root,
                &format!(
                    "end {:?} {} code {:?} after {} s: {}",
                    mode, inst.name, code, elapsed, ended.summary
                ),
            );
            let _ = app.emit("run-ended", ended);
        });
        return Ok(info);
    }

    let (tx, rx) = std::sync::mpsc::channel::<String>();
    for pipe in [
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
    ]
    .into_iter()
    .flatten()
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut r = BufReader::new(pipe);
            let mut buf = vec![];
            while r
                .read_until(b'\n', &mut buf)
                .map(|n| n > 0)
                .unwrap_or(false)
            {
                let s = String::from_utf8_lossy(&buf)
                    .trim_end_matches(['\r', '\n'])
                    .to_string();
                if tx.send(s).is_err() {
                    break;
                }
                buf.clear();
            }
        });
    }
    drop(tx);

    let pid = info.pid;
    let l_mode = l.mode;
    let told = l.ended.clone();
    let kind = l.kind.clone();
    let inst = l.install.clone();
    let player = l.player.clone();
    std::thread::spawn(move || {
        let _awake = crate::procs::KeepAwake::hold();
        let started = Instant::now();
        let watch_stop =
            l_mode == Mode::Preload && kind.preload.as_ref().is_some_and(|p| p.mode == "watch-log");
        // The settings-list start: closed once the layer's settings.ini stopped changing for
        // three seconds, or after three minutes.
        let ref_file = (l_mode == Mode::Reference).then(|| data_dir.join(crate::store::TITLE_ID).join("settings.ini"));
        let mut ref_seen: Option<(u64, Instant)> = None;
        let settle = kind.preload.as_ref().map(|p| p.settle_seconds).unwrap_or(0);
        // Only a game's live log can be turned off; a warm-up's progress always shows.
        let can_pause = l_mode == Mode::Play;
        let mut paused = false;
        let mut live = Live::new(&kind, want_fps, started);
        let mut log = fs::File::create(&log_path).ok();
        let mut tail: VecDeque<String> = VecDeque::new();
        let mut stop_sent = false;
        let gpu_stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let gpu = if l_mode == Mode::Play {
            Some(crate::perf::sample_gpu(pid, gpu_stop.clone()))
        } else {
            None
        };
        loop {
            let on = !can_pause || state.live_log.load(std::sync::atomic::Ordering::Relaxed);
            // Wake often only while there is something to time: making pipelines, or a pending
            // close after the completion line. Otherwise wait for the next line.
            let busy = (on && live.busy())
                || (watch_stop && live.done_at.is_some() && !stop_sent)
                || (ref_file.is_some() && !stop_sent);
            let wait = if busy {
                Duration::from_secs(1)
            } else {
                Duration::from_secs(30)
            };
            let line = match rx.recv_timeout(wait) {
                Ok(l) => Some(l),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            };
            if let Some(line) = line {
                let clean = live.clean(&line);
                if let Some(f) = log.as_mut() {
                    let _ = writeln!(f, "{clean}");
                }
                if on {
                    live.line(&clean);
                    let _ = app.emit("run-line", clean.clone());
                } else {
                    paused = true;
                }
                tail.push_back(clean);
                if tail.len() > 2000 {
                    tail.pop_front();
                }
            }
            if on {
                live.tick(&app);
            }
            if let (Some(f), false) = (&ref_file, stop_sent) {
                let len = fs::metadata(f).map(|m| m.len()).ok();
                let ready = match (len, ref_seen) {
                    (Some(n), Some((m, t))) if n == m && n > 0 => t.elapsed() >= Duration::from_secs(3),
                    (Some(n), _) => {
                        ref_seen = Some((n, Instant::now()));
                        false
                    }
                    (None, _) => false,
                };
                if ready || started.elapsed() >= Duration::from_secs(180) {
                    stop_sent = true;
                    let _ = app.emit(
                        "run-line",
                        if ready { tr!("run.settings_list_written_closing") } else { tr!("run.settings_list_not_written_closing") },
                    );
                    close_gracefully(pid);
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_secs(10));
                        if is_alive(pid) {
                            terminate(pid);
                        }
                    });
                }
            }
            if watch_stop && !stop_sent && live.queue_drained_without_line() {
                let _ = app.emit("run-line", tr!("run.completed_without_a_completion_line"));
                crate::log(
                    &state.root,
                    "preload: the queue stayed at 0 for 120 s with no completion line; counted as complete (check the layer type's doneLine for this layer version)",
                );
            }
            if watch_stop && !stop_sent {
                if let Some(t) = live.done_at {
                    if t.elapsed() >= Duration::from_secs(settle) {
                        stop_sent = true;
                        let _ = app.emit(
                            "run-line",
                            tr!("run.launcher_completion_line_seen_s_ago", settle = settle),
                        );
                        close_gracefully(pid);
                        let a = app.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_secs(45));
                            if is_alive(pid) {
                                let _ = a
                                    .emit("run-line", tr!("run.launcher_still_running_after_45_s"));
                                terminate(pid);
                            }
                        });
                    }
                }
            }
        }
        let status = child.wait().ok();
        let code = status.and_then(|s| s.code());
        gpu_stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let gpu = gpu.map(|g| g.lock().unwrap().clone()).unwrap_or_default();
        drop(log);
        let elapsed = started.elapsed().as_secs();
        let finished = live.done_at.is_some();
        // Lines skipped while the live log was off are read from the file for the summary.
        let (tail_text, scan) = if paused {
            read_log(&log_path, want_fps)
        } else {
            (
                tail.iter().cloned().collect::<Vec<_>>().join("\n"),
                live.scan,
            )
        };
        *state.run.lock().unwrap() = None;
        let mut ended = finish(
            &state,
            l_mode,
            &inst,
            &player,
            code,
            elapsed,
            &tail_text,
            &log_path,
            &scan,
            pid,
            started_unix,
            &data_dir,
            &gpu,
            &dx_before,
        );
        crate::log(
            &state.root,
            &format!(
                "end {:?} {} code {:?} after {} s: {}",
                l_mode, inst.name, code, elapsed, ended.summary
            ),
        );
        ended.finished = finished;
        let _ = app.emit("run-ended", ended.clone());
        if let Some(tx) = told {
            let _ = tx.send(ended);
        }
    });
    Ok(info)
}

fn finish(
    state: &Arc<AppState>,
    mode: Mode,
    inst: &Install,
    player: &Player,
    code: Option<i32>,
    elapsed: u64,
    tail: &str,
    log: &Path,
    scan: &Scan,
    pid: u32,
    started_unix: u64,
    data_dir: &Path,
    gpu: &[(f64, f64)],
    dx_before: &Option<(PathBuf, crate::dxcache::Snap)>,
) -> RunEnded {
    if let Some((dir, before)) = dx_before {
        let after = crate::dxcache::snapshot(dir);
        match crate::dxcache::record(&state.root.root, before, &after, &inst.kind, &inst.name) {
            Ok(p) if !p.is_empty() => crate::log(
                &state.root,
                &format!(
                    "shader cache: {} wrote {}",
                    inst.name,
                    p.into_iter().collect::<Vec<_>>().join(", ")
                ),
            ),
            Ok(_) => {}
            Err(e) => crate::log(&state.root, &format!("shader cache note FAILED: {e:#}")),
        }
    }
    // The layer's crash record, when it ended badly.
    let crash = if code.is_some_and(|c| c != 0) || code.is_none() {
        crate::output::read_crash_record(data_dir, pid, started_unix)
    } else {
        None
    };
    let errors =
        state
            .errors
            .lock()
            .unwrap()
            .matches_crash(&inst.kind, code, tail, crash.as_deref());
    let mut ended = RunEnded {
        player_id: player.id.clone(),
        elapsed_secs: elapsed,
        errors,
        log: log.display().to_string(),
        crash,
        shader_summary: if mode == Mode::Translate || mode == Mode::Preload {
            scan.shaders.summary(code != Some(0))
        } else {
            None
        },
        notes: scan.shaders.notes(),
        shaders: scan.shaders.clone(),
        ..RunEnded::bare(mode, code)
    };
    if mode == Mode::Reference {
        let f = crate::layerdata::reference_ini(&state.root, inst);
        ended.summary = match f
            .is_file()
            .then(|| crate::settings::set_source(&state.root, inst, &f))
        {
            Some(Ok(s)) => tr!("run.settings_list_made", keys = s.keys.len()),
            Some(Err(e)) => tr!("run.settings_list_unreadable", e = format!("{e:#}")),
            None => tr!("run.settings_list_missing").to_string(),
        };
        return ended;
    }
    if matches!(mode, Mode::Play | Mode::Preload)
        && state.kinds.lock().unwrap().kinds.get(&inst.kind).is_some_and(|k| k.pipeline_library)
    {
        match crate::pipelines::collect(&state.root, inst) {
            Ok(n) if n > 0 => crate::log(&state.root, &format!("pipeline library: {} added {n}", inst.name)),
            Ok(_) => {}
            Err(e) => crate::log(&state.root, &format!("pipeline library FAILED: {e:#}")),
        }
    }
    if mode == Mode::Play {
        let mut frames = scan.frames.clone();
        if !frames.has_reports() {
            if let Some(own) = own_log(&state.root, inst, started_unix) {
                for line in own.lines() {
                    frames.ingest(line);
                }
            }
        }
        if let Some(d) = frames.details(gpu) {
            ended.perf = d.perf.clone();
            let _ = crate::util::write_json(&log.with_extension("perf.json"), &d, false);
        }
    }
    if mode != Mode::Play {
        ended.summary = tr!(
            "run.ended_code_after_min",
            mode = format!("{:?}", mode),
            a1 = code.map(|c| c.to_string()).unwrap_or("?".into()),
            a2 = elapsed / 60
        );
        return ended;
    }
    let cfg = state.cfg.lock().unwrap().clone();
    let players_root = cfg.players_root(&state.root);
    match crate::post_run_saves(state, &cfg, &player.id, Some(&inst.name)) {
        Ok((zip, added)) => {
            ended.backup = zip.map(|z| z.display().to_string());
            ended.archived = added;
        }
        Err(e) => ended.summary = tr!("run.saves_step_failed", e = format!("{:#}", e)),
    }
    if player.sync_larp_folder && mode == Mode::Play {
        let pp = PlayerPaths::new(&players_root, &player.id);
        let r = {
            let _g = state.busy.lock().unwrap();
            crate::larpdir::push_here(&pp)
        };
        match r {
            Ok(r) => crate::log(
                &state.root,
                &format!("larp's folder for {}: {r}", player.name),
            ),
            Err(x) => ended.summary += &tr!("run.larp_folder_copy_failed", x = format!("{x:#}")),
        }
    }
    ended.settings_changes =
        crate::settings::after_exit(&state.root, &cfg, inst, player).unwrap_or_default();
    let sync_note = match (crate::sync_ctx(state), player.sync_id.is_empty()) {
        (Some(ctx), false) => {
            let pp = PlayerPaths::new(&players_root, &player.id);
            let summary = tr!("run.min_on", a0 = elapsed / 60, name = inst.name);
            Some(crate::sync::after_session(
                &ctx,
                &pp,
                &player.sync_id,
                &summary,
            ))
        }
        _ => None,
    };
    ended.summary.push_str(&tr!(
        "run.h_min_backup_new_save_archived",
        a0 = elapsed / 3600,
        a1 = (elapsed % 3600) / 60,
        a2 = if ended.backup.is_some() {
            tr!("run.backup_made")
        } else {
            tr!("run.backup_none")
        },
        archived = ended.archived
    ));
    if let Some(p) = &ended.perf {
        ended
            .summary
            .push_str(&tr!("run.perf_in_summary", perf = crate::perf::line(p)));
    }
    if let Some(n) = sync_note {
        ended.summary.push_str(&format!(". {n}"));
    }
    if let Ok(mut p) = crate::model::load_player(&players_root, &player.id) {
        p.last_played = now_iso();
        p.last_summary = ended.summary.clone();
        let _ = crate::model::save_player(&players_root, &p);
    }
    let pp = PlayerPaths::new(&players_root, &player.id);
    if let Ok(mut f) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(pp.history())
    {
        let line = serde_json::json!({"time": now_iso(), "install": inst.name, "code": code, "seconds": elapsed, "backup": ended.backup, "archived": ended.archived});
        let _ = writeln!(f, "{line}");
    }
    ended
}

/// The layer's own log file (its setting), when it was written during this run.
fn own_log(root: &Root, inst: &Install, started_unix: u64) -> Option<String> {
    if inst.own_log.trim().is_empty() {
        return None;
    }
    let p = root.resolve(&inst.own_log);
    let m = fs::metadata(&p).ok()?.modified().ok()?;
    let at = m.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    (at >= started_unix).then(|| crate::util::read_text(&p).ok()).flatten()
}

/// VODKA reads bindings from the player's data folder: give a new player someone's existing file.
fn ensure_bindings(players_root: &Path, pp: &PlayerPaths) -> Result<()> {
    if pp.bindings().exists() {
        return Ok(());
    }
    let mut candidates: Vec<(std::time::SystemTime, PathBuf)> = fs::read_dir(players_root)?
        .flatten()
        .map(|e| e.path().join("data").join("bindings.ini"))
        .filter(|p| p.is_file())
        .filter_map(|p| {
            fs::metadata(&p)
                .and_then(|m| m.modified())
                .ok()
                .map(|t| (t, p))
        })
        .collect();
    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    if let Some((_, src)) = candidates.first() {
        fs::copy(src, pp.bindings())?;
    }
    Ok(())
}

fn prune_logs(dir: &Path, tag: &str, keep: usize) {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with(&format!("{tag}-")))
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v.reverse();
    let bin = dir.join("_old");
    for p in v.into_iter().skip(keep.saturating_sub(1)) {
        let _ = fs::create_dir_all(&bin);
        let _ = fs::rename(&p, bin.join(p.file_name().unwrap()));
    }
}

fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

/// Ask the process to close its windows (WM_CLOSE through taskkill without /F).
pub fn close_gracefully(pid: u32) {
    let _ = hidden(Command::new("taskkill").args(["/PID", &pid.to_string()])).status();
}

pub fn terminate(pid: u32) {
    let _ = hidden(Command::new("taskkill").args(["/F", "/T", "/PID", &pid.to_string()])).status();
}

pub fn is_alive(pid: u32) -> bool {
    hidden(Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH"]))
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()))
        .unwrap_or(false)
}

/// Minimize (false) or bring back (true) the launcher window.
/// What the live log reads from the layer's lines: pipeline progress, FPS, and a warm-up's
/// completion line; progress goes to the Running tab at most once a second.
struct Live {
    ansi: Regex,
    rules: Vec<(Regex, crate::kinds::ProgressRule)>,
    preload: Option<crate::kinds::Preload>,
    done_regex: Vec<Regex>,
    /// `queued listed=` was seen: only then can "(0 being made)" mean the queue drained.
    listed_seen: bool,
    /// Since when "(0 being made)" has been the latest count, with no completion line.
    zero_since: Option<Instant>,
    prog: Progress,
    scan: Scan,
    samples: VecDeque<(Instant, u64)>,
    done_at: Option<Instant>,
    last_emit: Instant,
    last_sent: Option<Progress>,
    started: Instant,
}

impl Live {
    fn new(kind: &Kind, want_fps: bool, started: Instant) -> Live {
        Live {
            ansi: Regex::new(r"\x1b\[[0-9;?]*[A-Za-z]").unwrap(),
            rules: kind
                .progress
                .iter()
                .filter_map(|r| Regex::new(&r.pattern).ok().map(|re| (re, r.clone())))
                .collect(),
            preload: kind.preload.clone(),
            done_regex: kind
                .preload
                .as_ref()
                .map(|p| {
                    p.done_regex
                        .iter()
                        .filter_map(|r| Regex::new(r).ok())
                        .collect()
                })
                .unwrap_or_default(),
            listed_seen: false,
            zero_since: None,
            prog: Progress {
                unit: String::new(),
                left: None,
                done: None,
                total: None,
                queued: None,
                complete: false,
                elapsed_secs: 0,
                rate: None,
                eta_secs: None,
                fps: None,
                frame_ms: None,
            },
            scan: Scan {
                want_fps,
                ..Default::default()
            },
            samples: VecDeque::new(),
            done_at: None,
            last_emit: Instant::now() - Duration::from_secs(60),
            last_sent: None,
            started,
        }
    }

    fn clean(&self, line: &str) -> String {
        self.ansi.replace_all(line, "").to_string()
    }

    /// Pipelines are being made: the rate and ETA want a tick every second.
    fn busy(&self) -> bool {
        !self.prog.complete && (self.prog.left.is_some() || self.prog.done.is_some())
    }

    fn line(&mut self, clean: &str) {
        let prog = &mut self.prog;
        if self.scan.line(clean) {
            prog.fps = self.scan.fps.fps;
            prog.frame_ms = self.scan.fps.frame_ms;
        }
        for (re, rule) in &self.rules {
            if let Some(c) = re.captures(clean) {
                // A layer that goes on from shaders to pipelines starts counting anew.
                let counts = rule.fields.iter().any(|f| f != "complete");
                if counts && rule.unit != prog.unit {
                    (prog.left, prog.done, prog.total, prog.queued) = (None, None, None, None);
                    (prog.rate, prog.eta_secs) = (None, None);
                    prog.unit = rule.unit.clone();
                    self.samples.clear();
                }
                for (i, name) in rule.fields.iter().enumerate() {
                    let n = c.get(i + 1).and_then(|m| m.as_str().parse::<u64>().ok());
                    match name.as_str() {
                        "left" => prog.left = n,
                        "done" => prog.done = n,
                        "total" => prog.total = n,
                        "queued" => prog.queued = n,
                        "listed" => self.listed_seen = true,
                        "complete" => prog.complete = true,
                        _ => {}
                    }
                }
            }
        }
        // In play the layer never prints a completion line: "(0 being made)" is the end of
        // loading. New pipelines later (a new area) start the count again.
        match prog.left {
            Some(0) if !prog.complete => prog.complete = true,
            Some(l) if l > 0 && prog.complete && self.done_at.is_none() => {
                prog.complete = false;
                self.samples.clear();
            }
            _ => {}
        }
        if self.done_at.is_none()
            && self
                .preload
                .as_ref()
                .is_some_and(|p| p.is_done(clean, &self.done_regex))
        {
            self.done_at = Some(Instant::now());
            prog.complete = true;
        }
        // The safety net's clock: "(0 being made)" after the queue was listed.
        match prog.left {
            Some(0) if self.listed_seen => {
                self.zero_since.get_or_insert_with(Instant::now);
            }
            _ => self.zero_since = None,
        }
    }

    /// A warm-up whose layer printed no completion line (a newer wording, say) but whose
    /// queue has been empty for 120 s counts as complete. True the moment that happens.
    fn queue_drained_without_line(&mut self) -> bool {
        if self.done_at.is_some() {
            return false;
        }
        match self.zero_since {
            Some(t) if t.elapsed() >= Duration::from_secs(120) => {
                self.done_at = Some(Instant::now());
                self.prog.complete = true;
                true
            }
            _ => false,
        }
    }

    fn tick(&mut self, app: &AppHandle) {
        let prog = &mut self.prog;
        let samples = &mut self.samples;
        // Rate over the last 5 minutes: from falling "left" or rising "done".
        let now = Instant::now();
        let metric = prog.done.or(prog.left.map(|l| u64::MAX - l));
        if prog.complete {
            // Loading is over: no rate or ETA to keep.
            samples.clear();
            prog.rate = None;
            prog.eta_secs = None;
        } else if let Some(m) = metric {
            if samples
                .back()
                .is_none_or(|s| now.duration_since(s.0) >= Duration::from_secs(5))
            {
                samples.push_back((now, m));
            }
            while samples
                .front()
                .is_some_and(|s| now.duration_since(s.0) > Duration::from_secs(300))
            {
                samples.pop_front();
            }
            if let (Some(a), Some(b)) = (samples.front(), samples.back()) {
                let secs = b.0.duration_since(a.0).as_secs_f64();
                if secs >= 20.0 && b.1 >= a.1 {
                    let per_min = (b.1 - a.1) as f64 / secs * 60.0;
                    prog.rate = Some(per_min);
                    let remaining = match (prog.left, prog.done, prog.total) {
                        (Some(l), _, _) if prog.done.is_none() => Some(l),
                        (_, Some(d), Some(t)) => Some(t.saturating_sub(d)),
                        _ => None,
                    };
                    prog.eta_secs = remaining
                        .filter(|_| per_min > 0.0)
                        .map(|r| (r as f64 / per_min * 60.0) as u64);
                }
            }
        }
        // Send progress when it changed; the elapsed time alone only every 30 s.
        let key = |p: &Progress| {
            (
                p.unit.clone(),
                p.left,
                p.done,
                p.total,
                p.queued,
                p.complete,
                p.rate.map(|r| r as u64),
                p.eta_secs,
                p.fps.map(|f| (f * 10.0) as u64),
                p.frame_ms.map(|f| (f * 10.0) as u64),
            )
        };
        let changed = self.last_sent.as_ref().is_none_or(|l| key(l) != key(prog));
        if (changed && now.duration_since(self.last_emit) >= Duration::from_secs(1))
            || now.duration_since(self.last_emit) >= Duration::from_secs(30)
        {
            prog.elapsed_secs = self.started.elapsed().as_secs();
            let _ = app.emit("run-progress", prog.clone());
            self.last_sent = Some(prog.clone());
            self.last_emit = now;
        }
    }
}

/// A minimized game writes its own log file. While the live log is on, its new lines are read
/// every second: parsed as a live run's are, and the last 400 of each read shown.
fn tail_file(
    app: &AppHandle,
    state: &Arc<AppState>,
    kind: &Kind,
    want_fps: bool,
    started: Instant,
    path: &Path,
    done: &std::sync::atomic::AtomicBool,
) {
    use std::io::{Read, Seek, SeekFrom};
    use std::sync::atomic::Ordering::Relaxed;
    let mut live = Live::new(kind, want_fps, started);
    let mut pos = 0u64;
    let mut rest: Vec<u8> = vec![];
    while !done.load(Relaxed) {
        std::thread::sleep(Duration::from_secs(1));
        if !state.live_log.load(Relaxed) {
            continue;
        }
        let Ok(mut f) = fs::File::open(path) else {
            continue;
        };
        let mut buf = vec![];
        if f.seek(SeekFrom::Start(pos)).is_err() || f.read_to_end(&mut buf).is_err() {
            continue;
        }
        pos += buf.len() as u64;
        rest.extend_from_slice(&buf);
        let mut lines = vec![];
        while let Some(i) = rest.iter().position(|&b| b == b'\n') {
            let raw: Vec<u8> = rest.drain(..=i).collect();
            let clean = live.clean(String::from_utf8_lossy(&raw).trim_end_matches(['\r', '\n']));
            live.line(&clean);
            lines.push(clean);
        }
        if !lines.is_empty() {
            let from = lines.len().saturating_sub(400);
            let _ = app.emit("run-lines", lines.split_off(from));
        }
        live.tick(app);
    }
}

fn show_window(app: &AppHandle, show: bool) {
    if let Some(w) = app.get_webview_window("main") {
        if show {
            let _ = w.unminimize();
            let _ = w.set_focus();
        } else {
            let _ = w.minimize();
        }
    }
}

/// After an idle run: the log's last 2000 lines (colour codes removed) and what they say.
pub fn read_log(log: &Path, want_fps: bool) -> (String, Scan) {
    let ansi = Regex::new(r"\x1b\[[0-9;?]*[A-Za-z]").unwrap();
    let mut scan = Scan {
        want_fps,
        ..Default::default()
    };
    let text = fs::read(log)
        .map(|b| String::from_utf8_lossy(&b).to_string())
        .unwrap_or_default();
    let mut tail: VecDeque<String> = VecDeque::new();
    for line in text.lines() {
        let clean = ansi
            .replace_all(line.trim_end_matches('\r'), "")
            .to_string();
        scan.line(&clean);
        tail.push_back(clean);
        if tail.len() > 2000 {
            tail.pop_front();
        }
    }
    (tail.into_iter().collect::<Vec<_>>().join("\n"), scan)
}

#[cfg(test)]
mod layer_args_tests {
    use super::*;

    #[test]
    fn a_layers_own_arguments_go_before_the_games() {
        let a = vec!["run".to_string(), "--".into(), "-x".into()];
        let out = with_layer_args(a, &split_args("--stream-budget 4096 \"--note=a b\""), &["-windowed".into()]);
        assert_eq!(out, vec!["run", "--stream-budget", "4096", "--note=a b", "--", "-x", "-windowed"]);
        let out = with_layer_args(vec!["run".into()], &[" ".into()], &[]);
        assert_eq!(out, vec!["run"]);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_dlss_folder_without_ray_reconstruction_is_a_warning() {
        let t = tempfile::tempdir().unwrap();
        let root = Root {
            exe_dir: t.path().into(),
            root: t.path().into(),
            portable: true,
        };
        let d = t.path().join("dlss");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("nvngx_dlss.dll"), "x").unwrap();
        let inst = Install {
            dlss_path: d.display().to_string(),
            ..Default::default()
        };
        assert!(
            install_warnings(&root, &inst)
                .iter()
                .any(|w| w.contains("nvngx_dlssd.dll"))
        );
        std::fs::write(d.join("nvngx_dlssd.dll"), "x").unwrap();
        assert!(install_warnings(&root, &inst).is_empty());
    }

    use super::*;

    fn shipped() -> crate::kinds::Kinds {
        crate::kinds::Kinds::built_in()
    }

    #[test]
    fn each_layer_gets_its_folders_under_its_own_prefix() {
        unsafe { std::env::set_var("DARNER_STRAY_TEST", "1") };
        let t = tempfile::tempdir().unwrap();
        let exe_dir = t.path().join("layer");
        for f in ["fsr", "xess"] {
            std::fs::create_dir_all(exe_dir.join(f)).unwrap();
        }
        std::fs::write(
            exe_dir.join("fsr").join("amd_fidelityfx_loader_dx12.dll"),
            "x",
        )
        .unwrap();
        std::fs::write(exe_dir.join("xess").join("libxess.dll"), "x").unwrap();
        let root = Root {
            exe_dir: t.path().to_path_buf(),
            root: t.path().to_path_buf(),
            portable: true,
        };
        let cfg = Config {
            game_dir: "D:\\Game".into(),
            ..Default::default()
        };
        let kinds = shipped();
        let env_of = |kind: &str, exe: &str| {
            let inst = Install {
                kind: kind.into(),
                exe: exe_dir.join(exe).display().to_string(),
                cache_dir: "C:\\cache".into(),
                dlss_path: "C:\\dlss".into(),
                extra_env: vec![format!("{}_THIN=1", kinds.kinds[kind].prefix())],
                ..Default::default()
            };
            build_env(
            std::env::vars(),
            &cfg,
                &root,
                &inst,
                &kinds.kinds[kind],
                Path::new("C:\\P\\data"),
            )
        };
        let has = |env: &[(String, String)], k: &str| env.iter().any(|(ek, _)| ek == k);

        let d = env_of("darner", "darner.exe");
        for k in [
            "DARNER_GAME_DIR",
            "DARNER_CACHE_DIR",
            "DARNER_DATA_DIR",
            "DARNER_DLSS_PATH",
        ] {
            assert!(has(&d, k), "{k}");
        }
        assert!(has(&d, "DARNER_FSR_PATH") && has(&d, "DARNER_THIN"));
        assert!(!has(&d, "DARNER_XESS_PATH"), "Darner has no XeSS variable");
        assert!(
            !has(&d, "DARNER_STRAY_TEST"),
            "the parent's DARNER_* is dropped"
        );
        assert!(d.iter().all(|(k, _)| !k.starts_with("LARP_")));

        let m = env_of("mandy", "leonida.exe");
        assert!(has(&m, "LEONIDA_DATA_DIR") && has(&m, "LEONIDA_XESS_PATH"));
        let x = env_of("minixs", "MiniXS.exe");
        assert!(has(&x, "LARP_DATA_DIR") && has(&x, "LARP_XESS_PATH"));
        let l = env_of("larp", "larp.exe");
        assert!(
            has(&l, "LARP_FSR_PATH") && !has(&l, "LARP_XESS_PATH"),
            "as before"
        );
    }

    #[test]
    fn the_new_layers_options_and_commands_use_their_own_names() {
        let k = shipped();
        for (kind, prefix, preload) in [
            ("minixs", "LARP", "env-exit"),
            ("darner", "DARNER", "command"),
            ("mandy", "LEONIDA", "command"),
        ] {
            let kd = &k.kinds[kind];
            assert_eq!(kd.prefix(), prefix);
            assert!(!kd.launch_options.is_empty());
            for o in &kd.launch_options {
                let e = o.env.as_deref().unwrap();
                assert!(e.starts_with(&format!("{prefix}_")), "{kind}: {e}");
            }
            assert_eq!(kd.preload.as_ref().unwrap().mode, preload);
            assert_eq!(kd.play[0], "run");
            assert!(
                kd.mods
                    .as_ref()
                    .unwrap()
                    .off_env
                    .as_deref()
                    .unwrap()
                    .starts_with(prefix)
            );
        }
        assert_eq!(
            k.kinds["darner"].preload.as_ref().unwrap().args,
            ["preload", "{gameExe}"]
        );
        assert_eq!(
            k.kinds["mandy"].preload.as_ref().unwrap().args,
            ["first-start", "{gameExe}"]
        );
        assert_eq!(k.kinds["mandy"].default_data_parts(), ["leonida", "data"]);
        assert_eq!(k.kinds["vodka"].default_data_parts(), ["larp", "data"]);
        assert_eq!(k.kinds["vodka"].prefix(), "LARP");
    }

    #[test]
    fn env_is_clean() {
        unsafe { std::env::set_var("LARP_STRAY", "1") };
        let root = Root {
            exe_dir: PathBuf::from("C:\\L"),
            root: PathBuf::from("C:\\L"),
            portable: true,
        };
        let cfg = Config {
            game_dir: "D:\\Game".into(),
            ..Default::default()
        };
        let inst = Install {
            cache_dir: ".\\cache".into(),
            extra_env: vec!["LARP_NO_MODS=1".into()],
            ..Default::default()
        };
        let kind = shipped().kinds["vodka"].clone();
        let env = build_env(
            std::env::vars(),
            &cfg, &root, &inst, &kind, Path::new("C:\\P\\data"));
        assert!(
            install_warnings(&root, &inst)
                .iter()
                .any(|w| w.contains("LARP_NO_MODS=1"))
        );
        let mk = Kind {
            mods: Some(crate::kinds::ModsSupport {
                dir_env: None,
                off_env: Some("LARP_NO_MODS".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(
            mods_off_in_extra_env(&inst, &mk).as_deref(),
            Some("LARP_NO_MODS")
        );
        let get = |k: &str| env.iter().find(|(ek, _)| ek == k).map(|(_, v)| v.clone());
        assert!(get("LARP_STRAY").is_none());
        assert_eq!(get("LARP_CACHE_DIR").as_deref(), Some("C:\\L\\cache"));
        assert_eq!(
            get("LARP_MNK_BINDINGS").as_deref(),
            Some("C:\\P\\data\\bindings.ini")
        );
        assert_eq!(get("LARP_NO_MODS").as_deref(), Some("1"));
        assert!(get("LARP_SHADER_REPLACE").is_none());
        let args = expand(
            &[
                "run".into(),
                "{gameExe}".into(),
                "--execute".into(),
                "{consoleArgs}".into(),
            ],
            &cfg,
            &root,
            "series-s",
        );
        assert_eq!(
            args,
            vec![
                "run",
                "D:\\Game\\game_scarlett_master.exe",
                "--execute",
                "--console",
                "series-s"
            ]
        );
    }

    #[test]
    fn options_mods_and_game_args() {
        let kinds: crate::kinds::Kinds =
            crate::kinds::Kinds::built_in();
        let vodka = &kinds.kinds["vodka"];
        let mut inst = Install {
            kind: "vodka".into(),
            ..Default::default()
        };
        inst.options.insert("resolution".into(), "2560x1440".into());
        inst.options.insert("dlss_preset".into(), "K".into());
        inst.options.insert("skip_intro".into(), "skip".into());
        let mut p = Player::default();
        p.options.insert("dlss_preset".into(), "J".into());
        p.options.insert("pipeline_banner".into(), "show".into());
        p.options.insert("resolution".into(), String::new());
        p.mods = "player".into();
        let crate::kinds::Resolved { env, game_args: game, .. } = option_env(vodka, &inst, &p, Path::new("C:\\P\\mods"), None);
        let get = |k: &str| env.iter().find(|(ek, _)| ek == k).map(|(_, v)| v.clone());
        assert_eq!(
            get("LARP_RESOLUTION"),
            Some(Some("2560x1440".into())),
            "empty = the install's"
        );
        assert_eq!(
            get("LARP_DLSS_PRESET"),
            Some(Some("J".into())),
            "the player's wins"
        );
        assert_eq!(
            get("LARP_HIDE_PIPELINE_BANNER"),
            Some(None),
            "a choice can unset"
        );
        assert_eq!(get("LARP_MODS_DIR"), Some(Some("C:\\P\\mods".into())));
        assert_eq!(get("LARP_RT"), None, "not chosen: untouched");
        // A value the kind doesn't list is still passed as it is.
        let mut odd = p.clone();
        odd.options.insert("resolution".into(), "2048x1152".into());
        let crate::kinds::Resolved { env, .. } = option_env(vodka, &inst, &odd, Path::new("x"), None);
        assert!(env.contains(&("LARP_RESOLUTION".into(), Some("2048x1152".into()))));
        // An option the kind doesn't list at all goes under its own prefix (VODKA's RT on Darner).
        let all = shipped();
        let mut rt = std::collections::BTreeMap::new();
        rt.insert("rt".to_string(), "hardware".to_string());
        rt.insert("ultrawide".to_string(), "default".to_string());
        let f = all.kinds["darner"].foreign_options(&all, &std::collections::BTreeMap::new(), &rt);
        assert_eq!(f, [("DARNER_RT".to_string(), Some("hardware".to_string()))]);
        assert!(
            all.kinds["vodka"]
                .foreign_options(&all, &std::collections::BTreeMap::new(), &rt)
                .is_empty()
        );
        assert_eq!(game, vec!["-skipToIIS"]);
        p.mods = "off".into();
        let crate::kinds::Resolved { env, .. } = option_env(vodka, &inst, &p, Path::new("x"), None);
        assert!(env.contains(&("LARP_NO_MODS".into(), Some("1".into()))));
        // larp has no player mods folder and no intro option.
        let larp = &kinds.kinds["larp"];
        p.mods = "player".into();
        let crate::kinds::Resolved { env, game_args: game, .. } = option_env(
            larp,
            &Install {
                kind: "larp".into(),
                options: inst.options.clone(),
                ..Default::default()
            },
            &p,
            Path::new("x"),
            None,
        );
        assert!(env.iter().all(|(k, _)| k != "LARP_MODS_DIR"));
        assert!(game.is_empty());
        let a = with_game_args(vec!["run".into(), "g.exe".into()], &["-skipToIIS".into()]);
        assert_eq!(a, vec!["run", "g.exe", "--", "-skipToIIS"]);
        let a = with_game_args(vec!["run".into(), "--".into(), "-x".into()], &["-y".into()]);
        assert_eq!(a, vec!["run", "--", "-x", "-y"]);
        assert_eq!(with_game_args(vec!["run".into()], &[]), vec!["run"]);
        // Every choice of every option has a label and a value; an option without choices
        // takes a value of one's own.
        for k in kinds.kinds.values() {
            for o in &k.launch_options {
                assert!(
                    (!o.choices.is_empty() || o.custom.is_some())
                        && o.choices
                            .iter()
                            .all(|c| !c.value.is_empty() && !c.label.is_empty()),
                    "{}",
                    o.key
                );
            }
        }
        assert_eq!(
            vodka.prepare_modes["balanced"],
            vec!["--prepare-mode", "balanced"]
        );
    }

    #[test]
    fn fsr_and_xess_folders_beside_the_exe() {
        let t = tempfile::tempdir().unwrap();
        let root = Root {
            exe_dir: t.path().into(),
            root: t.path().into(),
            portable: true,
        };
        fs::create_dir_all(t.path().join("fsr")).unwrap();
        fs::create_dir_all(t.path().join("xess")).unwrap();
        fs::write(t.path().join("fsr\\amd_fidelityfx_loader_dx12.dll"), b"").unwrap();
        let inst = Install {
            kind: "vodka".into(),
            exe: t.path().join("vodka.exe").display().to_string(),
            ..Default::default()
        };
        let env = build_env(
            std::env::vars(),
            &Config::default(),
            &root,
            &inst,
            &shipped().kinds["vodka"],
            Path::new("C:\\d"),
        );
        let get = |k: &str| env.iter().find(|(ek, _)| ek == k).map(|(_, v)| v.clone());
        assert_eq!(
            get("LARP_FSR_PATH"),
            Some(t.path().join("fsr").display().to_string())
        );
        assert_eq!(get("LARP_XESS_PATH"), None, "empty folder");
    }

    #[test]
    fn idle_log_is_read_after_exit() {
        let t = tempfile::tempdir().unwrap();
        let log = t.path().join("run.log");
        let mut text = String::new();
        for i in 0..2100 {
            text.push_str(&format!("\x1b[32mINFO\x1b[0m line {i}\r\n"));
        }
        text.push_str("30.0 fps, 33.3 ms/frame\r\nshader replacement a.dxil is retired; the translation is used\r\n");
        fs::write(&log, text).unwrap();
        let (tail, scan) = read_log(&log, true);
        assert_eq!(tail.lines().count(), 2000);
        assert!(!tail.contains('\x1b') && !tail.contains('\r'));
        assert!(tail.ends_with("the translation is used"));
        assert_eq!(scan.fps.fps, Some(30.0));
        assert_eq!(scan.shaders.retired, 1);
        let (_, off) = read_log(&log, false);
        assert_eq!(off.fps.fps, None, "FPS off: not read");
    }

    #[test]
    fn cache_inside_larp_root_only_blocks_source_builds() {
        let t = tempfile::tempdir().unwrap();
        let repo = t.path().join("vodka");
        fs::create_dir_all(repo.join("target\\release")).unwrap();
        fs::create_dir_all(repo.join("portable")).unwrap();
        fs::write(repo.join(".larp-root"), b"").unwrap();
        fs::write(repo.join("target\\release\\vodka.exe"), b"").unwrap();
        fs::write(repo.join("portable\\vodka.exe"), b"").unwrap();
        let root = Root {
            exe_dir: t.path().into(),
            root: t.path().into(),
            portable: true,
        };
        let mut kinds = Kinds::default();
        kinds.kinds.insert("vodka".into(), shipped().kinds["vodka"].clone());
        let mut inst = Install {
            name: "v".into(),
            kind: "vodka".into(),
            exe: repo.join("portable\\vodka.exe").display().to_string(),
            cache_dir: repo.join("portable\\cache").display().to_string(),
            ..Default::default()
        };
        assert!(
            validate_install(&root, &kinds, &inst).is_empty(),
            "portable: allowed"
        );
        assert_eq!(install_warnings(&root, &inst).len(), 1, "but warned");
        inst.exe = repo
            .join("target\\release\\vodka.exe")
            .display()
            .to_string();
        inst.shader_replace = repo.join("target").display().to_string();
        assert!(
            validate_install(&root, &kinds, &inst)
                .iter()
                .any(|p| p.contains("source build refuses"))
        );
        assert!(install_warnings(&root, &inst).is_empty());
    }

    #[test]
    fn dlss5_option_points_the_layer_at_its_folder() {
        let t = tempfile::tempdir().unwrap();
        let root = Root {
            exe_dir: t.path().into(),
            root: t.path().into(),
            portable: true,
        };
        let exe = t.path().join("vodka.exe");
        let kinds: crate::kinds::Kinds =
            crate::kinds::Kinds::built_in();
        let kind = kinds.kinds["vodka"].clone();
        let mut inst = Install::default();
        let mut p = Player::default();
        let pm = t.path().join("pm");
        assert!(
            dlss5_for_run(&root, &exe, &kind, &inst, &p, &pm)
                .unwrap()
                .is_empty()
        );
        inst.options.insert("dlss5".into(), "on".into());
        // A type that doesn't offer it starts without it, even when a profile asks.
        assert!(
            dlss5_for_run(&root, &exe, &kinds.kinds["darner"], &inst, &p, &pm)
                .unwrap()
                .is_empty()
        );
        assert!(
            dlss5_for_run(&root, &exe, &kind, &inst, &p, &pm).is_err(),
            "not set up"
        );
        let src = t.path().join("src");
        fs::create_dir_all(&src).unwrap();
        let files: Vec<PathBuf> = [
            "nvngx_dlss.dll",
            "nvngx_dlssnr.dll",
            "ReShade64.dll",
            "renodx-dlss5.addon64",
        ]
        .iter()
        .map(|n| {
            fs::write(src.join(n), n).unwrap();
            src.join(n)
        })
        .collect();
        crate::dlss5::add_files(&exe, &files, &t.path().join("_to_delete")).unwrap();
        let env = dlss5_for_run(&root, &exe, &kind, &inst, &p, &pm).unwrap();
        assert!(env.contains(&(
            "LARP_DLSS_PATH".into(),
            t.path().join("dlss5").display().to_string()
        )));
        assert!(env.iter().any(|(k, _)| k == "LARP_MODS_DIR"));
        // A ReShade profile (a settings profile's) moves ReShade's base folder to it; one
        // that is gone stops the run with a reason; the player's "none" wins.
        inst.options.insert(RESHADE_KEY.into(), "look".into());
        assert!(dlss5_for_run(&root, &exe, &kind, &inst, &p, &pm).is_err());
        crate::reshade::create(&root.root, "Look", "", None).unwrap();
        let env = dlss5_for_run(&root, &exe, &kind, &inst, &p, &pm).unwrap();
        let base = crate::reshade::dir(&root.root, "look")
            .display()
            .to_string();
        assert!(env.contains(&("RESHADE_BASE_PATH_OVERRIDE".into(), base)));
        p.options.insert(RESHADE_KEY.into(), "install".into());
        let env = dlss5_for_run(&root, &exe, &kind, &inst, &p, &pm).unwrap();
        assert!(env.contains(&(
            "RESHADE_BASE_PATH_OVERRIDE".into(),
            crate::dlss5::reshade_dir(&exe).display().to_string()
        )));
        // The player turns it off for themselves; with nothing chosen anywhere it is off.
        p.options.insert(RESHADE_KEY.into(), "off".into());
        assert!(
            dlss5_for_run(&root, &exe, &kind, &inst, &p, &pm)
                .unwrap()
                .is_empty()
        );
        p.options.clear();
        inst.options.clear();
        assert!(
            dlss5_for_run(&root, &exe, &kind, &inst, &p, &pm)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn vodka_0_8_options_console_profiles_and_done_lines() {
        let kinds = shipped();
        let vodka = &kinds.kinds["vodka"];
        let none = std::collections::BTreeMap::new();
        let mut p = std::collections::BTreeMap::new();
        p.insert("playstation_input".to_string(), "native".to_string());
        p.insert("sdl_input".to_string(), "off".to_string());
        p.insert("sl_reflex_limit".to_string(), "16667".to_string());
        p.insert("fix_cube_arrays".to_string(), "off".to_string());
        // PlayStation input native passes both of its variables.
        let crate::kinds::Resolved { env, .. } = vodka.resolve_options_for(&none, &p, Some((0, 8, 0)));
        let get = |env: &[(String, Option<String>)], k: &str| {
            env.iter().find(|(ek, _)| ek == k).map(|(_, v)| v.clone())
        };
        assert_eq!(get(&env, "LARP_DUALSENSE"), Some(Some("native".into())));
        assert_eq!(get(&env, "LARP_DS_SDL"), Some(Some("0".into())));
        assert_eq!(get(&env, "LARP_SDL"), Some(Some("0".into())));
        assert_eq!(get(&env, "LARP_SL_REFLEX_LIMIT"), Some(Some("16667".into())));
        assert_eq!(get(&env, "LARP_CUBE_ARRAYS"), Some(Some("0".into())));
        // Not chosen: nothing passed.
        assert_eq!(get(&env, "LARP_PINGPONG_EXCHANGE"), None);
        // A 0.7.6 layer doesn't get the 0.8.0 options; an unknown version does.
        let crate::kinds::Resolved { env, .. } = vodka.resolve_options_for(&none, &p, Some((0, 7, 6)));
        assert_eq!(get(&env, "LARP_SDL"), None);
        assert_eq!(get(&env, "LARP_DUALSENSE"), Some(Some("native".into())));
        let crate::kinds::Resolved { env, .. } = vodka.resolve_options_for(&none, &p, None);
        assert_eq!(get(&env, "LARP_SDL"), Some(Some("0".into())));
        // The warm-manifest and translator hints.
        let o = |k: &str| vodka.launch_options.iter().find(|o| o.key == k).unwrap();
        assert!(o("pingpong_exchange").identity && o("pingpong_exchange").retranslates);
        assert!(o("owned_addons").identity && !o("owned_addons").retranslates);
        assert_eq!(o("sdl_input").since, "0.8.0");
        assert_eq!(
            vodka
                .launch_options
                .iter()
                .filter(|o| o.group == "advanced")
                .count(),
            12
        );
        // PS5 Pro only on VODKA, Tequila and larp-more-better, as Series X.
        for (k, kd) in &kinds.kinds {
            let has = kd.console_profile("ps5-pro").is_some();
            assert_eq!(has, ["vodka", "tequila", "larp-more-better"].contains(&k.as_str()), "{k}");
        }
        let pro = vodka.console_profile("ps5-pro").unwrap();
        assert_eq!(pro.settings.len(), 47);
        assert_eq!(pro.since, "0.8.0");
        let lmb = kinds.kinds["larp-more-better"].console_profile("ps5-pro").unwrap();
        assert_eq!(lmb.env["LARP_FG_BACKEND"], "streamline");
        assert_eq!(lmb.env.len(), 10);
        assert_eq!(lmb.settings["upscaler"], "dlss-rr");
        // Both VODKA completion lines count, inside a tracing line.
        let pre = vodka.preload.as_ref().unwrap();
        let line = "2026-12-12T23:01:20Z  INFO larp_gpu::pipeline::make: pipelines: startup queue drained, switching to steady workers made=102793";
        assert!(pre.is_done(line, &[]));
        assert!(pre.is_done("x pipelines: every queued one is made, the title gets its input", &[]));
        assert!(!pre.is_done("pipelines: (12 being made)", &[]));
        // An older file's single string still reads.
        let old: crate::kinds::Preload =
            serde_json::from_str(r#"{"mode":"watch-log","doneLine":"a b"}"#).unwrap();
        assert_eq!(old.done_line, vec!["a b"]);
        // The progress rule's complete matches both wordings.
        let rule = vodka
            .progress
            .iter()
            .find(|r| r.fields == ["complete"])
            .unwrap();
        let re = Regex::new(&rule.pattern).unwrap();
        assert!(re.is_match(line));
        assert!(re.is_match("pipelines: every queued one is made"));
        // The translate command names the console only through {prepareConsoleArgs}.
        assert!(
            vodka
                .translate
                .as_ref()
                .unwrap()
                .contains(&"{prepareConsoleArgs}".to_string())
        );
    }

    /// larp-more-better 0.8.1 changed its PS5 Pro preset and brought Beer RR; older ones keep theirs.
    #[test]
    fn larp_more_better_ps5_pro_and_beer_rr_by_version() {
        let kinds = shipped();
        let t = tempfile::tempdir().unwrap();
        let root = Root { exe_dir: t.path().into(), root: t.path().into(), portable: true };
        // What `play` passes with the preset put on, and with nothing chosen.
        let start = |v, options: &std::collections::BTreeMap<String, String>| {
            let kind = kinds.for_version("larp-more-better", Some(v)).unwrap();
            let cfg = Config { game_dir: "G:\\Game".into(), ..Default::default() };
            let inst = Install { kind: "larp-more-better".into(), exe: "larp.exe".into(), cache_dir: "C:\\cache".into(), ..Default::default() };
            let player = Player { options: options.clone(), ..Default::default() };
            let (mode, args, extra) = tool_start(&kind, &cfg, &root, "", "play", false).unwrap();
            assemble(std::iter::empty(), &Parts {
                cfg: &cfg, root: &root, kinds: &kinds, inst: &inst, kind: &kind, player: &player, mode,
                data_dir: Path::new("P:\\data"), player_mods: Path::new("P:\\mods"), version: Some(v),
                dlss5_env: &[], args: &args, extra_env: &extra,
            })
        };
        let pro = |v| kinds.for_version("larp-more-better", Some(v)).unwrap().console_profile("ps5-pro").unwrap().clone();
        let keys = [
            "upscaler_mode", "rr_mode", "max_tex_upgrades_per_frame", "texture_streaming_quality",
            "ped_max_texture_quality", "ped_prop_max_texture_quality", "weapon_max_texture_quality", "local_shadow_quality",
        ];
        let values = |v| { let p = pro(v); keys.map(|k| p.settings[k].clone()) };

        assert_eq!(values((0, 8, 1)), ["balanced", "default", "20", "high", "ultra", "ultra", "high", "medium"]);
        let (_, env) = start((0, 8, 1), &pro((0, 8, 1)).options);
        for (k, v) in [("LARP_RR_RAW", "1"), ("LARP_RR_RAW_TITLE", "beer"), ("LARP_RT_ULTRA", "crisp")] {
            assert!(env.contains(&(k.into(), v.into())), "{k}: {env:?}");
        }
        assert!(env.iter().all(|(k, _)| k != "LARP_DLSS_PRESET"));
        // With LARP_CONFIG it would read lmb.toml in place of settings.ini and bindings.ini.
        assert!(env.iter().all(|(k, _)| k != "LARP_CONFIG"));

        // The preset leaves Beer RR's water and glass guides out; Beer RR on its own doesn't.
        let guides = |(_, env): &(Vec<String>, Vec<(String, String)>)| env.iter().find(|(k, _)| k == "LARP_RR_RAW_GUIDES").map(|(_, v)| v.clone());
        let with = |more: &[(&str, &str)]| {
            let mut o = pro((0, 8, 1)).options;
            o.extend(more.iter().map(|(k, v)| (k.to_string(), v.to_string())));
            o
        };
        for v in [(0, 8, 1), (0, 9, 0)] {
            assert_eq!(guides(&start(v, &pro(v).options)).as_deref(), Some("off"));
            assert_eq!(guides(&start(v, &with(&[("rr_raw", "on")]))), None);
            assert_eq!(guides(&start(v, &with(&[("rr_raw", "off")]))), None);
            assert_eq!(guides(&start(v, &with(&[("rr_raw_guides", "on")]))).as_deref(), Some("surfaces"));
        }
        // The preset on the player: a choice on the layer or its profile (they are one by now), a
        // line of the layer's and one for every layer all win over it.
        let layer = |options: &[(&str, &str)], line: &str, global: &str| {
            let kind = kinds.for_version("larp-more-better", Some((0, 8, 1))).unwrap();
            let lines = |l: &str| Some(l.to_string()).filter(|l| !l.is_empty());
            let cfg = Config {
                game_dir: "G:\\Game".into(),
                global_env: lines(global).map(|line| crate::store::GlobalVar { line, on: true }).into_iter().collect(),
                ..Default::default()
            };
            let inst = Install {
                kind: "larp-more-better".into(), exe: "larp.exe".into(), cache_dir: "C:\\cache".into(),
                options: options.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
                extra_env: lines(line).into_iter().collect(),
                ..Default::default()
            };
            let player = Player { options: pro((0, 8, 1)).options, ..Default::default() };
            let (mode, args, extra) = tool_start(&kind, &cfg, &root, "", "play", false).unwrap();
            guides(&assemble(std::iter::empty(), &Parts {
                cfg: &cfg, root: &root, kinds: &kinds, inst: &inst, kind: &kind, player: &player, mode,
                data_dir: Path::new("P:\\data"), player_mods: Path::new("P:\\mods"), version: Some((0, 8, 1)),
                dlss5_env: &[], args: &args, extra_env: &extra,
            }))
        };
        assert_eq!(layer(&[], "", "").as_deref(), Some("off"));
        assert_eq!(layer(&[("rr_raw_guides", "on")], "", "").as_deref(), Some("surfaces"));
        assert_eq!(layer(&[], "LARP_RR_RAW_GUIDES=surfaces", "").as_deref(), Some("surfaces"));
        assert_eq!(layer(&[], "", "LARP_RR_RAW_GUIDES=surfaces").as_deref(), Some("surfaces"));

        let none = Default::default();
        for v in [(0, 6, 3), (0, 8, 0)] {
            assert_eq!(values(v), ["quality", "balanced", "default", "medium", "high", "high", "medium", "high"]);
            assert!(pro(v).options.is_empty());
            assert_eq!((pro(v).env.len(), pro(v).env["LARP_DLSS_PRESET"].as_str(), pro(v).env["LARP_RT_ULTRA"].as_str()), (9, "k", "off"));
            // Also for a player who chose the preset on 0.8.1.
            assert_eq!(start(v, &pro((0, 8, 1)).options), start(v, &none));
            assert_eq!(start(v, &with(&[("rr_raw_guides", "on")])), start(v, &none));
        }
        assert_eq!(pro((0, 6, 3)).settings.len(), pro((0, 8, 1)).settings.len());

        // The types that borrow it keep the one they had, whatever their own version number.
        let mut borrow = vec![];
        for (id, kind) in &kinds.kinds {
            for v in [None, Some((0, 6, 3)), Some((9, 0, 0))] {
                let offered = kinds.console_profiles_for(id, v);
                if kind.console_profiles.is_empty() {
                    assert_eq!((offered.len(), &offered[0].settings), (1, &pro((0, 6, 3)).settings), "{id}");
                    assert!(offered[0].options.is_empty(), "{id}");
                } else {
                    assert_eq!(offered[0].settings, kinds.for_version(id, v).unwrap().console_profiles[0].settings, "{id}");
                }
            }
            if kind.console_profiles.is_empty() {
                borrow.push(id.as_str());
            }
        }
        assert_eq!(borrow, ["darner", "larp", "mandy", "minixs", "victory", "victory-suspect"]);
    }

    /// What VODKA 0.9.0 changed: older layers, and Tequila, keep what they had.
    #[test]
    fn vodka_0_9_0_has_options_older_ones_and_tequila_do_not() {
        let kinds = shipped();
        let p: std::collections::BTreeMap<String, String> = [
            ("no_letterbox", "remove"), ("layer_mods", "skip"), ("rr_water", "off"), ("swap_buffers", "4"),
            ("fix_secondary_mip_bias", "soft"), ("resolution", "5120x2160"), ("d3d12_background", "no-work"),
        ].map(|(k, v)| (k.to_string(), v.to_string())).into();
        let sent = |id: &str, ver| {
            let k = kinds.for_version(id, Some(ver)).unwrap();
            let mut env = k.resolve_options_for(&Default::default(), &p, Some(ver)).env;
            env.sort();
            env.into_iter().filter_map(|(k, v)| Some(format!("{}={}", k.strip_prefix("LARP_")?, v?))).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(sent("vodka", (0, 9, 0)), "D3D12_BG_MODE=no-work MODS_DIR_ONLY=1 NO_LETTERBOX=1 RESOLUTION=5120x2160 RR_WATER=0 SECONDARY_MIP_BIAS=soft SWAPCHAIN_BUFFERS=4");
        assert_eq!(sent("vodka", (0, 8, 1)), "D3D12_BG_MODE=no-work RESOLUTION=5120x2160 SECONDARY_MIP_BIAS=soft SWAP_BUFFERS=4");
        assert_eq!(sent("tequila", (0, 5, 2)), "RESOLUTION=5120x2160 SWAP_BUFFERS=4");
        // The rain fix is on by itself from 0.9.0: only "off" is passed. The DLSS preset's default is never passed.
        let one = |id: &str, ver, k: &str, v: &str| {
            let p = [(k.to_string(), v.to_string())].into();
            kinds.for_version(id, Some(ver)).unwrap().resolve_options_for(&Default::default(), &p, Some(ver)).env
        };
        assert_eq!(one("vodka", (0, 9, 0), "rain_fix", "on"), [("LARP_RAIN_FIX".to_string(), None)]);
        assert!(one("vodka", (0, 9, 0), "none", "").is_empty());
        assert_eq!(one("vodka", (0, 9, 0), "rain_fix", "off"), [("LARP_RAIN_FIX".to_string(), Some("0".to_string()))]);
        assert_eq!(one("vodka", (0, 8, 1), "rain_fix", "on"), [("LARP_RAIN_FIX".to_string(), Some("1".to_string()))]);
        assert_eq!(one("vodka", (0, 9, 0), "frame_pacing", "off"), [("LARP_FRAME_PACING".to_string(), Some("0".to_string()))]);
        for k in ["frame_pacing", "full_reflections", "color_filter"] {
            assert!(one("vodka", (0, 8, 1), k, "off").is_empty(), "{k}");
        }
        let starts_at = |id: &str, ver, key: &str| kinds.for_version(id, ver).unwrap().launch_options.iter().find(|o| o.key == key).map(|o| o.default.clone());
        assert_eq!((starts_at("vodka", Some((0, 8, 1)), "rain_fix").as_deref(), starts_at("vodka", None, "rain_fix").as_deref()), (Some("off"), Some("on")));
        assert_eq!(starts_at("tequila", None, "rain_fix"), None);
        // The sizes on offer, and the settings shaders are made for.
        let sizes = |id: &str, ver| kinds.for_version(id, ver).unwrap().launch_options.iter().find(|o| o.key == "resolution").unwrap().choices.len();
        assert_eq!((sizes("vodka", Some((0, 8, 1))), sizes("vodka", Some((0, 9, 0))), sizes("vodka", None)), (11, 24, 24));
        assert_eq!((sizes("tequila", Some((0, 5, 2))), sizes("tequila", None)), (11, 11));
        assert_eq!(kinds.options_of_version("vodka", Some((0, 8, 1))).unwrap().iter().find(|o| o.key == "resolution").unwrap().choices.len(), 11);
        assert!(kinds.options_of_version("vodka", None).is_none() && kinds.options_of_version("larp", Some((1, 3, 0))).is_none());
        let made_for = |id: &str, ver| kinds.for_version(id, Some(ver)).unwrap().prepare.unwrap().settings;
        assert_eq!(made_for("vodka", (0, 9, 0)), ["depth_of_field", "vignette", "dark_edges", "heat_haze", "anisotropic_filtering"]);
        assert_eq!(made_for("vodka", (0, 8, 1)).len(), 4);
        assert_eq!(made_for("tequila", (0, 5, 2)).len(), 4);
    }

    /// Tequila is built on VODKA but numbers its versions on its own and lacks some of its options.
    #[test]
    fn tequila_is_vodka_with_its_own_versions_and_options() {
        let kinds = shipped();
        let (t, v) = (&kinds.kinds["tequila"], &kinds.kinds["vodka"]);
        assert_eq!((t.prefix(), &t.play, &t.preload.as_ref().unwrap().done_line), (v.prefix(), &v.play, &v.preload.as_ref().unwrap().done_line));
        assert_eq!(t.default_data_parts(), v.default_data_parts());
        let versions: Vec<_> = t.libraries.iter().map(|(k, l)| (k, &l.version)).collect();
        assert_eq!(versions, v.libraries.iter().map(|(k, l)| (k, &l.version)).collect::<Vec<_>>());
        // Its prepare-shaders has no --console, so it isn't asked about one.
        assert!(t.translate_capabilities.is_none() && !crate::caps::asks(t));
        // Not in its source: LARP_SDL, LARP_PRESENT_MAX_INFLIGHT and others.
        for k in ["sdl_input", "present_max_inflight", "texture_async_upload", "geometry_fullest_first", "fix_rounded_point_samples", "fix_submerged_volume_columns", "fix_secondary_mip_bias"] {
            assert!(v.launch_options.iter().any(|o| o.key == k) && !t.launch_options.iter().any(|o| o.key == k), "{k}");
        }
        // None of VODKA's version numbers are left: Tequila 0.5.2 has what VODKA 0.8.0 brought.
        assert!(t.launch_options.iter().all(|o| o.since.is_empty() || o.since.starts_with("0.") && o.since.as_str() <= "0.5.2"));
        let picked = |ver| {
            let p = [("reflex_cpu_sleep", "never"), ("dlss_nr_legacy", "off"), ("subrender_workers", "8")];
            let p = p.map(|(k, v)| (k.to_string(), v.to_string())).into();
            let mut env = t.resolve_options_for(&Default::default(), &p, Some(ver)).env;
            env.sort();
            env.into_iter().filter_map(|(k, v)| Some(format!("{k}={}", v?))).collect::<Vec<_>>()
        };
        assert_eq!(picked((0, 5, 2)), ["LARP_NR_DIRECT_LEGACY=0", "LARP_REFLEX_CPU_SLEEP=never", "LARP_SUBRENDER_WORKERS=8"]);
        assert_eq!(picked((0, 4, 3)), ["LARP_NR_DIRECT_LEGACY=0", "LARP_SUBRENDER_WORKERS=8"]);
        // --prepare-mode came in 0.3.0.
        assert_eq!(kinds.for_version("tequila", Some((0, 2, 0))).unwrap().prepare_modes["balanced"], ["--pipelines"]);
        assert_eq!(kinds.for_version("tequila", Some((0, 5, 2))).unwrap().prepare_modes, v.prepare_modes);
        let pro = &t.console_profile("ps5-pro").unwrap().settings;
        assert_eq!((pro.len(), pro["vrs_enabled"].as_str(), pro["bvh_quality"].as_str()), (47, "off", "ultra"));
    }

    #[test]
    fn progress_says_what_it_counts_and_starts_anew_for_the_next_thing() {
        let kinds = crate::kinds::Kinds::built_in();
        let mut live = Live::new(&kinds.kinds["tequila"], false, Instant::now());
        live.line("PROGRESS 22528/25985");
        assert_eq!((live.prog.unit.as_str(), live.prog.done, live.prog.total), ("shaders", Some(22528), Some(25985)));
        // Suspect goes on to its pipelines in the same run.
        let mut live = Live::new(&kinds.kinds["victory-suspect"], false, Instant::now());
        live.line("PROGRESS 25985/25985");
        live.line("prepare   100 / 6229 made");
        assert_eq!((live.prog.unit.as_str(), live.prog.done, live.prog.total), ("", Some(100), Some(6229)));
        let mut live = Live::new(&kinds.kinds["victory"], false, Instant::now());
        live.line("23000 shaders in the cache, file 28 of 35 (80 %, 84 % of bytes), 50 s");
        assert_eq!((live.prog.unit.as_str(), live.prog.done), ("files", Some(28)));
        live.line("56000 of 56507, 383 s");
        assert_eq!((live.prog.unit.as_str(), live.prog.done), ("", Some(56000)));
    }

    #[test]
    fn a_warm_up_with_an_empty_queue_and_no_completion_line_ends() {
        let kinds = shipped();
        let mut live = Live::new(&kinds.kinds["vodka"], false, Instant::now());
        // "(0 being made)" before the queue was listed doesn't count.
        live.line("pipelines: (0 being made)");
        assert!(live.zero_since.is_none());
        live.line("pipelines: queued listed=500 queued=500");
        live.line("pipelines: (12 being made)");
        assert!(live.zero_since.is_none());
        live.line("pipelines: (0 being made)");
        assert!(live.zero_since.is_some());
        assert!(!live.queue_drained_without_line(), "not before 120 s");
        live.zero_since = Some(Instant::now() - Duration::from_secs(121));
        assert!(live.queue_drained_without_line());
        assert!(live.done_at.is_some());
        assert!(!live.queue_drained_without_line(), "only once");
        // The completion line itself ends it at once.
        let mut live = Live::new(&kinds.kinds["vodka"], false, Instant::now());
        let l = live.clean("\x1b[32m INFO\x1b[0m pipelines: startup queue drained, switching to steady workers");
        live.line(&l);
        assert!(live.done_at.is_some());
    }
}
