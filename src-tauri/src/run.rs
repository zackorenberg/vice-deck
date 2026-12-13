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
use tauri::{AppHandle, Emitter};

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
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub left: Option<u64>,
    pub done: Option<u64>,
    pub total: Option<u64>,
    pub queued: Option<u64>,
    pub complete: bool,
    pub elapsed_secs: u64,
    /// Items a minute over the last 5 minutes.
    pub rate: Option<f64>,
    pub eta_secs: Option<u64>,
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
}

/// The environment of spec 3.2: the parent's minus every LARP_* / VODKA_*, plus the launch's.
pub fn build_env(
    cfg: &Config,
    root: &Root,
    inst: &Install,
    kind: &Kind,
    data_dir: &Path,
) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = std::env::vars()
        .filter(|(k, _)| {
            let u = k.to_ascii_uppercase();
            !u.starts_with("LARP_") && !u.starts_with("VODKA_")
        })
        .collect();
    let mut set = |k: &str, v: String| {
        if !v.trim().is_empty() {
            env.retain(|(ek, _)| !ek.eq_ignore_ascii_case(k));
            env.push((k.to_string(), v));
        }
    };
    set(
        "LARP_GAME_DIR",
        root.resolve(&cfg.game_dir).display().to_string(),
    );
    set(
        "LARP_CACHE_DIR",
        root.resolve(&inst.cache_dir).display().to_string(),
    );
    set("LARP_DATA_DIR", data_dir.display().to_string());
    if let Some(var) = &kind.bindings_env {
        let file = kind
            .bindings_file
            .clone()
            .unwrap_or_else(|| "bindings.ini".into());
        set(var, data_dir.join(file).display().to_string());
    }
    let opt = |s: &str| {
        if s.trim().is_empty() {
            String::new()
        } else {
            root.resolve(s).display().to_string()
        }
    };
    set("LARP_SHADER_REPLACE", opt(&inst.shader_replace));
    set("LARP_DLSS_PATH", opt(&inst.dlss_path));
    set("LARP_STREAMLINE_DIR", opt(&inst.streamline_dir));
    set("LARP_SDL_PATH", opt(&inst.sdl_path));
    for line in &inst.extra_env {
        if let Some((k, v)) = line.split_once('=') {
            set(k.trim(), v.trim().to_string());
        }
    }
    env
}

pub fn expand(template: &[String], cfg: &Config, root: &Root, console: &str) -> Vec<String> {
    let game_dir = root.resolve(&cfg.game_dir);
    let game_exe = game_dir.join(&cfg.game_exe_name);
    let mut out = vec![];
    for a in template {
        match a.as_str() {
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

/// Spec 5.1 validation. Returns problems (empty = fine).
pub fn validate_install(root: &Root, kinds: &Kinds, inst: &Install) -> Vec<String> {
    let mut v = vec![];
    if inst.name.trim().is_empty() {
        v.push("Name is empty.".into());
    }
    if !kinds.kinds.contains_key(&inst.kind) {
        v.push(format!("Kind '{}' is not in layer_kinds.json.", inst.kind));
    }
    let exe = root.resolve(&inst.exe);
    if !exe.is_file() {
        v.push(format!("Executable not found: {}", exe.display()));
    }
    if inst.cache_dir.trim().is_empty() {
        v.push("Cache folder is empty.".into());
    } else {
        let c = root.resolve(&inst.cache_dir);
        if let Some(r) = under_larp_root(&c) {
            v.push(format!(
                "Cache folder is inside {} (holds .larp-root); the layer refuses it.",
                r.display()
            ));
        }
    }
    for (label, p) in [
        ("Shader replace", &inst.shader_replace),
        ("DLSS", &inst.dlss_path),
        ("Streamline", &inst.streamline_dir),
        ("SDL", &inst.sdl_path),
    ] {
        if !p.trim().is_empty() && !root.resolve(p).exists() {
            v.push(format!("{label} folder not found: {p}"));
        }
    }
    // A source build of VODKA must point at its shader-replace folder.
    if inst.kind == "vodka"
        && inst.shader_replace.trim().is_empty()
        && exe.display().to_string().contains("\\target\\")
    {
        v.push("A VODKA source build (exe under target\\) needs Shader replace set to <repo>\\target\\shader-replace.".into());
    }
    for line in &inst.extra_env {
        if !line.trim().is_empty() && !line.contains('=') {
            v.push(format!("Extra environment line without '=': {line}"));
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
}

/// Prepare and start; returns at once. The waiter thread does the post-run steps and emits `run-ended`.
pub fn start(app: AppHandle, state: Arc<AppState>, l: Launch) -> Result<RunInfo> {
    let cfg = state.cfg.lock().unwrap().clone();
    let root = state.root.clone();
    {
        let run = state.run.lock().unwrap();
        if let Some(r) = run.as_ref() {
            bail!(
                "{} is already running ({:?}). Stop it first.",
                r.install_name,
                r.mode
            );
        }
    }
    if state.busy.try_lock().is_err() {
        bail!("A save operation is in progress.");
    }
    let names = state.kinds.lock().unwrap().process_names();
    let running = crate::procs::running_layers(&names);
    if !running.is_empty() {
        bail!("{} is running. Close it first.", running.join(", "));
    }
    let problems = validate_install(&root, &state.kinds.lock().unwrap(), &l.install);
    if !problems.is_empty() {
        bail!("{}", problems.join("\n"));
    }
    let game_exe = root.resolve(&cfg.game_dir).join(&cfg.game_exe_name);
    if matches!(l.mode, Mode::Play | Mode::Preload) && !game_exe.is_file() {
        bail!("Game executable not found: {}", game_exe.display());
    }
    let players_root = cfg.players_root(&root);
    let pp = PlayerPaths::new(&players_root, &l.player.id);
    pp.ensure()?;
    if let Some(r) = under_larp_root(&pp.data()) {
        bail!(
            "The player's data folder is inside {} (holds .larp-root); the layer refuses it.",
            r.display()
        );
    }
    if l.mode == Mode::Play || l.mode == Mode::Preload {
        crate::settings::write_before_launch(&root, &cfg, &l.install, &l.player)?;
        if l.kind.bindings_env.is_some() {
            ensure_bindings(&players_root, &pp)?;
        }
    }

    let exe = root.resolve(&l.install.exe);
    let mut env = build_env(&cfg, &root, &l.install, &l.kind, &pp.data());
    for (k, v) in &l.extra_env {
        env.retain(|(ek, _)| !ek.eq_ignore_ascii_case(k));
        env.push((k.clone(), v.clone()));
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
    };
    let log_path = log_dir.join(format!("{tag}-{}.log", now_stamp()));
    prune_logs(&log_dir, tag, 20);

    let mut cmd = Command::new(&exe);
    cmd.args(&l.args)
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let command_line = format!(
        "\"{}\" {}",
        exe.display(),
        l.args
            .iter()
            .map(|a| if a.contains(' ') {
                format!("\"{a}\"")
            } else {
                a.clone()
            })
            .collect::<Vec<_>>()
            .join(" ")
    );
    let mut child = cmd
        .spawn()
        .with_context(|| format!("starting {}", exe.display()))?;
    let info = RunInfo {
        pid: child.id(),
        mode: l.mode,
        install_id: l.install.id.clone(),
        install_name: l.install.name.clone(),
        player_id: l.player.id.clone(),
        started: now_iso(),
        log: log_path.display().to_string(),
        command: command_line.clone(),
    };
    *state.run.lock().unwrap() = Some(info.clone());
    crate::log(
        &root,
        &format!(
            "start {:?} {} as {}: {}",
            l.mode, l.install.name, l.player.id, command_line
        ),
    );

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
    let kind = l.kind.clone();
    let inst = l.install.clone();
    let player = l.player.clone();
    std::thread::spawn(move || {
        let _awake = crate::procs::KeepAwake::hold();
        let started = Instant::now();
        let ansi = Regex::new(r"\x1b\[[0-9;?]*[A-Za-z]").unwrap();
        let rules: Vec<(Regex, Vec<String>)> = kind
            .progress
            .iter()
            .filter_map(|r| Regex::new(&r.pattern).ok().map(|re| (re, r.fields.clone())))
            .collect();
        let done_line = kind
            .preload
            .as_ref()
            .map(|p| p.done_line.clone())
            .unwrap_or_default();
        let settle = kind.preload.as_ref().map(|p| p.settle_seconds).unwrap_or(0);
        let watch_stop =
            l_mode == Mode::Preload && kind.preload.as_ref().is_some_and(|p| p.mode == "watch-log");
        let mut log = fs::File::create(&log_path).ok();
        let mut tail: VecDeque<String> = VecDeque::new();
        let mut prog = Progress {
            left: None,
            done: None,
            total: None,
            queued: None,
            complete: false,
            elapsed_secs: 0,
            rate: None,
            eta_secs: None,
        };
        let mut samples: VecDeque<(Instant, u64)> = VecDeque::new();
        let mut done_at: Option<Instant> = None;
        let mut stop_sent = false;
        let mut last_emit = Instant::now() - Duration::from_secs(60);
        let mut last_sent: Option<Progress> = None;
        loop {
            // Wake often only while there is something to time: making pipelines, or a pending
            // close after the completion line. Otherwise wait for the next line.
            let busy = (!prog.complete && (prog.left.is_some() || prog.done.is_some()))
                || (watch_stop && done_at.is_some() && !stop_sent);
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
                let clean = ansi.replace_all(&line, "").to_string();
                if let Some(f) = log.as_mut() {
                    let _ = writeln!(f, "{clean}");
                }
                for (re, fields) in &rules {
                    if let Some(c) = re.captures(&clean) {
                        for (i, name) in fields.iter().enumerate() {
                            let n = c.get(i + 1).and_then(|m| m.as_str().parse::<u64>().ok());
                            match name.as_str() {
                                "left" => prog.left = n,
                                "done" => prog.done = n,
                                "total" => prog.total = n,
                                "queued" => prog.queued = n,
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
                    Some(l) if l > 0 && prog.complete && done_at.is_none() => {
                        prog.complete = false;
                        samples.clear();
                    }
                    _ => {}
                }
                if !done_line.is_empty() && clean.contains(&done_line) && done_at.is_none() {
                    done_at = Some(Instant::now());
                    prog.complete = true;
                }
                tail.push_back(clean.clone());
                if tail.len() > 2000 {
                    tail.pop_front();
                }
                let _ = app.emit("run-line", clean);
            }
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
            let changed = last_sent.as_ref().is_none_or(|l| {
                (
                    l.left,
                    l.done,
                    l.total,
                    l.queued,
                    l.complete,
                    l.rate.map(|r| r as u64),
                    l.eta_secs,
                ) != (
                    prog.left,
                    prog.done,
                    prog.total,
                    prog.queued,
                    prog.complete,
                    prog.rate.map(|r| r as u64),
                    prog.eta_secs,
                )
            });
            if (changed && now.duration_since(last_emit) >= Duration::from_secs(1))
                || now.duration_since(last_emit) >= Duration::from_secs(30)
            {
                prog.elapsed_secs = started.elapsed().as_secs();
                let _ = app.emit("run-progress", prog.clone());
                last_sent = Some(prog.clone());
                last_emit = now;
            }
            if watch_stop && !stop_sent {
                if let Some(t) = done_at {
                    if t.elapsed() >= Duration::from_secs(settle) {
                        stop_sent = true;
                        let _ = app.emit(
                            "run-line",
                            format!(
                                "[launcher] completion line seen {settle} s ago: closing the layer"
                            ),
                        );
                        close_gracefully(pid);
                        let a = app.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_secs(45));
                            if is_alive(pid) {
                                let _ = a.emit(
                                    "run-line",
                                    "[launcher] still running after 45 s: terminating".to_string(),
                                );
                                terminate(pid);
                            }
                        });
                    }
                }
            }
        }
        let status = child.wait().ok();
        let code = status.and_then(|s| s.code());
        drop(log);
        let elapsed = started.elapsed().as_secs();
        let tail_text = tail.iter().cloned().collect::<Vec<_>>().join("\n");
        *state.run.lock().unwrap() = None;
        let ended = finish(
            &state, l_mode, &inst, &player, code, elapsed, &tail_text, &log_path,
        );
        crate::log(
            &state.root,
            &format!(
                "end {:?} {} code {:?} after {} s: {}",
                l_mode, inst.name, code, elapsed, ended.summary
            ),
        );
        let _ = app.emit("run-ended", ended);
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
) -> RunEnded {
    let errors = state.errors.lock().unwrap().matches(&inst.kind, code, tail);
    let mut ended = RunEnded {
        mode,
        player_id: player.id.clone(),
        code,
        elapsed_secs: elapsed,
        summary: String::new(),
        backup: None,
        archived: 0,
        settings_changes: vec![],
        errors,
        log: log.display().to_string(),
    };
    if mode != Mode::Play {
        ended.summary = format!(
            "{:?} ended (code {}) after {} min",
            mode,
            code.map(|c| c.to_string()).unwrap_or("?".into()),
            elapsed / 60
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
        Err(e) => ended.summary = format!("Saves step FAILED: {e:#}. "),
    }
    ended.settings_changes =
        crate::settings::after_exit(&state.root, &cfg, inst, player).unwrap_or_default();
    let sync_note = match (crate::sync_ctx(state), player.sync_id.is_empty()) {
        (Some(ctx), false) => {
            let pp = PlayerPaths::new(&players_root, &player.id);
            let summary = format!("{} min on {}", elapsed / 60, inst.name);
            Some(crate::sync::after_session(
                &ctx,
                &pp,
                &player.sync_id,
                &summary,
            ))
        }
        _ => None,
    };
    ended.summary.push_str(&format!(
        "{} h {} min, backup {}, {} new save{} archived",
        elapsed / 3600,
        (elapsed % 3600) / 60,
        if ended.backup.is_some() {
            "made"
        } else {
            "none (no saves yet)"
        },
        ended.archived,
        if ended.archived == 1 { "" } else { "s" }
    ));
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

#[cfg(test)]
mod tests {
    use super::*;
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
        let kind = Kind {
            bindings_env: Some("LARP_MNK_BINDINGS".into()),
            ..Default::default()
        };
        let env = build_env(&cfg, &root, &inst, &kind, Path::new("C:\\P\\data"));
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
}
