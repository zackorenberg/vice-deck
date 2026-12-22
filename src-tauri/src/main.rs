#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Playthrough Launcher: players, settings profiles and save archives for larp-family layers.

#[macro_use]
mod i18n;
mod chapters;
mod caps;
mod cmdvars;
mod detect;
mod layerzip;
mod zips;
mod discover;
mod dlss5;
mod dxcache;
mod errors;
mod freeup;
mod ini;
mod kinds;
mod layerdata;
mod larpdir;
mod libraries;
mod layertypes;
mod model;
mod mods;
mod output;
mod perf;
mod portable;
mod prepare;
mod pipelines;
mod presets;
mod preview;
mod procs;
mod recycle;
mod recognise;
mod reshade;
mod run;
mod saves;
mod scripts;
mod settings;
mod setup;
#[cfg(test)]
mod starts;
mod store;
mod sync;
mod trash;
mod typefiles;
mod update;
mod util;

use anyhow::{Context, Result, bail};
use chapters::Chapters;
use model::{Player, PlayerPaths, Profile};
use serde::Serialize;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use store::{Config, Install, Root};
use tauri::State;

pub struct AppState {
    pub root: Root,
    pub cfg: Mutex<Config>,
    pub kinds: Mutex<kinds::Kinds>,
    pub errors: Mutex<errors::ErrorDb>,
    pub run: Mutex<Option<run::RunInfo>>,
    /// The preparation running, or how the last one ended.
    pub job: Mutex<Option<prepare::Job>>,
    /// The running game's live log is on (see `RunInfo::live`).
    pub live_log: std::sync::atomic::AtomicBool,
    /// Held during any save operation (backup, archive, restore, import).
    pub busy: Mutex<()>,
}

type S<'a> = State<'a, Arc<AppState>>;
type R<T> = std::result::Result<T, String>;

fn e<T>(r: Result<T>) -> R<T> {
    r.map_err(|e| format!("{e:#}"))
}

pub fn log(root: &Root, msg: &str) {
    let p = root.root.join("logs").join("launcher.log");
    // Kept to 5 MiB: the full file becomes launcher.log.1 (the one before that goes).
    if std::fs::metadata(&p).is_ok_and(|m| m.len() >= 5 << 20) {
        let _ = std::fs::rename(&p, root.root.join("logs").join("launcher.log.1"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(p)
    {
        let _ = writeln!(f, "{} {msg}", util::now_iso());
    }
}

fn chapters_path(st: &AppState) -> PathBuf {
    st.root.root.join("chapters.json")
}

fn load_chapters(st: &AppState) -> Chapters {
    Chapters::load(&chapters_path(st)).unwrap_or_else(|_| {
        serde_json::from_str(include_str!("../defaults/chapters.json")).unwrap()
    })
}

fn players_root(st: &AppState) -> PathBuf {
    st.cfg.lock().unwrap().players_root(&st.root)
}

/// Refuse save work while any layer runs or another save operation is going on.
fn assert_quiet(st: &AppState) -> Result<()> {
    if st.run.lock().unwrap().is_some() {
        bail!(tr!("main.a_layer_is_running_from_the"));
    }
    let running = procs::running_layers(&st.kinds.lock().unwrap().process_names());
    if !running.is_empty() {
        bail!(tr!(
            "main.is_running_close_the_game_first",
            running = running.join(", ")
        ));
    }
    Ok(())
}

/// Spec 8.1: zip the player's saves folder, then archive new saves. Returns (zip, archived count).
pub fn post_run_saves(
    st: &AppState,
    cfg: &Config,
    player_id: &str,
    install: Option<&str>,
) -> Result<(Option<PathBuf>, usize)> {
    let _g = st.busy.lock().unwrap();
    let pr = cfg.players_root(&st.root);
    let p = model::load_player(&pr, player_id)?;
    let pp = PlayerPaths::new(&pr, player_id);
    let zip = saves::backup(
        &pp.saves(),
        &pp.backups(),
        cfg.backup_keep.max(1),
        &p.pinned_backups,
    )?;
    let added = saves::archive(&pp.saves(), &pp.library(), install)?;
    copy_to_save_manager(st, cfg, &p, &pp);
    Ok((zip, added.len()))
}

/// For a player with the option on, copy archived saves the save manager's library lacks.
/// A failure is logged and never stops the session's own archiving.
fn copy_to_save_manager(st: &AppState, cfg: &Config, p: &Player, pp: &PlayerPaths) -> usize {
    if !p.copy_to_save_manager || cfg.save_manager_dir.trim().is_empty() {
        return 0;
    }
    let dest = st.root.resolve(&cfg.save_manager_dir).join("library");
    match saves::mirror(&pp.library(), &dest) {
        Ok(n) => {
            if n > 0 {
                log(
                    &st.root,
                    &format!("{n} saves of {} copied to {}", p.name, dest.display()),
                );
            }
            n
        }
        Err(x) => {
            log(
                &st.root,
                &format!(
                    "copying {}'s saves to {} failed: {x:#}",
                    p.name,
                    dest.display()
                ),
            );
            0
        }
    }
}

// ---------- sync ----------

/// The sync context when a sync folder is set (sync is off otherwise).
pub fn sync_ctx(st: &AppState) -> Option<sync::Ctx> {
    let cfg = st.cfg.lock().unwrap();
    if cfg.sync_folder.trim().is_empty() {
        return None;
    }
    Some(sync::Ctx {
        dir: st.root.resolve(&cfg.sync_folder).join("playthrough-sync"),
        machine: sync::Machine {
            id: cfg.machine_id.clone(),
            name: cfg.machine_name.clone(),
        },
        root: st.root.root.clone(),
        lock_wait: std::time::Duration::from_secs(15),
    })
}

fn computer_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| tr!("main.this_pc").to_string())
}

/// Give this PC an id once, and a new one when the launcher folder was copied to another PC.
fn ensure_machine(cfg: &mut Config) -> bool {
    let host = computer_name();
    if cfg.machine_id.is_empty() || cfg.machine_host != host {
        cfg.machine_id = sync::new_machine_id();
        cfg.machine_host = host.clone();
        if cfg.machine_name.is_empty() || cfg.machine_name == cfg.machine_host {
            cfg.machine_name = host;
        }
        return true;
    }
    false
}

fn keep_of(cfg: &Config, p: &Player) -> (usize, Vec<String>) {
    (cfg.backup_keep.max(1), p.pinned_backups.clone())
}

/// A shared player's sync context and paths, or an error for a player that isn't synced.
fn synced(st: &AppState, player_id: &str) -> Result<(sync::Ctx, Player, PlayerPaths)> {
    let pr = players_root(st);
    let p = model::load_player(&pr, player_id)?;
    if p.sync_id.is_empty() {
        bail!(tr!("main.isn_t_synced", name = p.name));
    }
    let Some(ctx) = sync_ctx(st) else {
        bail!(tr!("main.no_sync_folder_is_set_choose"));
    };
    let pp = PlayerPaths::new(&pr, player_id);
    Ok((ctx, p, pp))
}

#[tauri::command]
fn set_sync(st: S, folder: String, machine_name: String) -> R<()> {
    let folder = folder.trim().to_string();
    if !folder.is_empty() {
        let p = st.root.resolve(&folder);
        if !p.is_dir() {
            return Err(tr!("main.isn_t_a_folder_this_pc", a0 = p.display()));
        }
    }
    let mut cfg = st.cfg.lock().unwrap();
    cfg.sync_folder = if folder.is_empty() {
        folder
    } else {
        st.root.store(&folder)
    };
    if !machine_name.trim().is_empty() {
        cfg.machine_name = machine_name.trim().to_string();
    }
    ensure_machine(&mut cfg);
    e(cfg.save(&st.root))?;
    drop(cfg);
    if let Some(ctx) = sync_ctx(&st) {
        e(ctx.reachable())?;
    }
    Ok(())
}

/// Before Play on a synced player: runs off the UI thread (the lock check waits 15 s).
#[tauri::command]
async fn sync_prepare(st: State<'_, Arc<AppState>>, player_id: String) -> R<sync::Prepared> {
    let st = st.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        e(assert_quiet(&st))?;
        let (ctx, p, pp) = e(synced(&st, &player_id))?;
        let cfg = st.cfg.lock().unwrap().clone();
        let (count, pinned) = keep_of(&cfg, &p);
        let _g = st.busy.lock().unwrap();
        e(sync::prepare(
            &ctx,
            &pp,
            &p.sync_id,
            &sync::Keep {
                count,
                pinned: &pinned,
            },
        ))
    })
    .await
    .map_err(|x| x.to_string())?
}

#[tauri::command]
async fn sync_now(st: State<'_, Arc<AppState>>, player_id: String) -> R<String> {
    let st = st.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        e(assert_quiet(&st))?;
        let (ctx, p, pp) = e(synced(&st, &player_id))?;
        let cfg = st.cfg.lock().unwrap().clone();
        let (count, pinned) = keep_of(&cfg, &p);
        let _g = st.busy.lock().unwrap();
        e(sync::sync_now(
            &ctx,
            &pp,
            &p.sync_id,
            &sync::Keep {
                count,
                pinned: &pinned,
            },
        ))
    })
    .await
    .map_err(|x| x.to_string())?
}

#[tauri::command]
async fn sync_resolve(
    st: State<'_, Arc<AppState>>,
    player_id: String,
    keep_id: String,
) -> R<String> {
    let st = st.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        e(assert_quiet(&st))?;
        let (ctx, p, pp) = e(synced(&st, &player_id))?;
        let cfg = st.cfg.lock().unwrap().clone();
        let (count, pinned) = keep_of(&cfg, &p);
        let _g = st.busy.lock().unwrap();
        e(sync::resolve(
            &ctx,
            &pp,
            &p.sync_id,
            &keep_id,
            &sync::Keep {
                count,
                pinned: &pinned,
            },
        ))
    })
    .await
    .map_err(|x| x.to_string())?
}

#[tauri::command]
fn sync_force_unlock(st: S, player_id: String, confirm_name: String) -> R<String> {
    let (ctx, p, _) = e(synced(&st, &player_id))?;
    if confirm_name.trim() != p.name {
        return Err(tr!("main.type_the_player_s_name_to", name = p.name));
    }
    e(sync::force_unlock(&ctx, &p.sync_id))
}

#[tauri::command]
async fn sync_share(st: State<'_, Arc<AppState>>, player_id: String) -> R<()> {
    let st = st.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        e(assert_quiet(&st))?;
        let Some(ctx) = sync_ctx(&st) else {
            return Err(tr!("main.choose_a_sync_folder_under_paths").to_string());
        };
        let pr = players_root(&st);
        let mut p = e(model::load_player(&pr, &player_id))?;
        if !p.sync_id.is_empty() {
            return Err(tr!("main.is_already_synced", name = p.name));
        }
        let pp = PlayerPaths::new(&pr, &player_id);
        let _g = st.busy.lock().unwrap();
        p.sync_id = e(sync::share(&ctx, &pp, &p.name))?;
        e(model::save_player(&pr, &p))
    })
    .await
    .map_err(|x| x.to_string())?
}

#[tauri::command]
fn sync_remote_players(st: S) -> R<Vec<sync::RemoteView>> {
    let Some(ctx) = sync_ctx(&st) else {
        return Ok(vec![]);
    };
    e(sync::remote_players(&ctx))
}

/// Link a shared player to a local one; with no local player, make one with the shared name.
#[tauri::command]
fn sync_join(st: S, sync_id: String, player_id: Option<String>) -> R<String> {
    e(assert_quiet(&st))?;
    let Some(ctx) = sync_ctx(&st) else {
        return Err(tr!("main.choose_a_sync_folder_under_paths").to_string());
    };
    let pr = players_root(&st);
    let players = model::list_players(&pr);
    if let Some(p) = players.iter().find(|p| p.sync_id == sync_id) {
        return Err(tr!("main.is_already_linked_to_that_shared", name = p.name));
    }
    let remote = e(sync::remote_players(&ctx))?;
    let Some(r) = remote.iter().find(|r| r.sync_id == sync_id) else {
        return Err(tr!("main.that_player_isn_t_in_the").to_string());
    };
    let mut p = match player_id.filter(|s| !s.is_empty()) {
        Some(id) => e(model::load_player(&pr, &id))?,
        None => {
            let cfg = st.cfg.lock().unwrap().clone();
            e(model::create_player(&st.root, &cfg, &r.name))?
        }
    };
    if !p.sync_id.is_empty() {
        return Err(tr!(
            "main.is_already_synced_with_another_shared",
            name = p.name
        ));
    }
    let pp = PlayerPaths::new(&pr, &p.id);
    e(pp.ensure())?;
    e(sync::join(&ctx, &pp, &sync_id))?;
    p.sync_id = sync_id;
    e(model::save_player(&pr, &p))?;
    Ok(p.id)
}

#[tauri::command]
fn sync_stop(st: S, player_id: String) -> R<()> {
    let pr = players_root(&st);
    let mut p = e(model::load_player(&pr, &player_id))?;
    if p.sync_id.is_empty() {
        return Ok(());
    }
    if st
        .run
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|r| r.player_id == player_id)
    {
        return Err(tr!("main.close_the_game_first").to_string());
    }
    if let Some(ctx) = sync_ctx(&st) {
        sync::stop(&ctx, &PlayerPaths::new(&pr, &player_id), &p.sync_id);
    }
    p.sync_id.clear();
    e(model::save_player(&pr, &p))
}

#[tauri::command]
fn sync_history(st: S, player_id: String) -> R<Vec<sync::HistoryItem>> {
    let (ctx, p, pp) = e(synced(&st, &player_id))?;
    e(sync::history(&ctx, &pp, &p.sync_id))
}

/// At start: send what a previous run left and clear this PC's leftover locks.
fn recover_sync(st: Arc<AppState>) {
    std::thread::spawn(move || {
        let Some(ctx) = sync_ctx(&st) else { return };
        if assert_quiet(&st).is_err() || ctx.reachable().is_err() {
            return;
        }
        let cfg = st.cfg.lock().unwrap().clone();
        let pr = cfg.players_root(&st.root);
        for p in model::list_players(&pr)
            .into_iter()
            .filter(|p| !p.sync_id.is_empty())
        {
            let pp = PlayerPaths::new(&pr, &p.id);
            let s = sync::status(&ctx, &pp, &p.sync_id, false);
            if s.state == "pushPending" || s.state == "staleOwnLock" {
                let (count, pinned) = keep_of(&cfg, &p);
                let Ok(_g) = st.busy.try_lock() else { return };
                match sync::sync_now(
                    &ctx,
                    &pp,
                    &p.sync_id,
                    &sync::Keep {
                        count,
                        pinned: &pinned,
                    },
                ) {
                    Ok(m) => ctx.log(&format!("{}: at start: {m}", p.sync_id)),
                    Err(x) => ctx.log(&format!("{}: at start: {x:#}", p.sync_id)),
                }
            }
        }
    });
}

// ---------- state ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlayerCard {
    player: Player,
    percent: Option<f64>,
    mission: Option<String>,
    chapter: Option<String>,
    saves: usize,
    data_dir: String,
    sync: Option<sync::Status>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InstallView {
    install: Install,
    problems: Vec<String>,
    warnings: Vec<String>,
    shares_cache_with: Vec<String>,
    has_schema: bool,
    /// DLSS 5 files beside the layer: "ready", "incomplete" or "" (none).
    dlss5: String,
    /// The layer's version and whether its shader preparation takes the console.
    caps: caps::Caps,
    /// The layer's own settings.ini is in its data folder (its settings list's source).
    reference: bool,
    /// The console profiles this layer is offered (`Kinds::console_profiles_for`).
    console_profiles: Vec<kinds::ConsoleProfile>,
    /// The launch options of the layer's own version, when they aren't the type's newest.
    launch_options: Option<Vec<kinds::LaunchOption>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppView {
    version: &'static str,
    root: String,
    exe_dir: String,
    portable: bool,
    /// Edited data files of an older version, kept but no longer read.
    set_aside: Vec<String>,
    config: Config,
    players: Vec<PlayerCard>,
    profiles: Vec<Profile>,
    reshade_profiles: Vec<reshade::View>,
    installs: Vec<InstallView>,
    kinds: Vec<String>,
    /// Each kind's launch options, preparation modes and mods support.
    kind_defs: BTreeMap<String, kinds::Kind>,
    /// The files in layer-types\: what each adds or changes, and what is wrong with it.
    type_files: Vec<typefiles::View>,
    running: Option<run::RunInfo>,
    job: Option<prepare::Job>,
    running_layers: Vec<String>,
    game_exe_found: bool,
}

#[tauri::command]
fn get_state(st: S) -> R<AppView> {
    let cfg = st.cfg.lock().unwrap().clone();
    let pr = cfg.players_root(&st.root);
    let ch = load_chapters(&st);
    let ctx = sync_ctx(&st);
    let running_player = st.run.lock().unwrap().as_ref().map(|r| r.player_id.clone());
    let players = model::list_players(&pr)
        .into_iter()
        .map(|p| {
            let pp = PlayerPaths::new(&pr, &p.id);
            let lib = saves::library_entries(&pp.library());
            let last = lib
                .iter()
                .find(|e| e.info.autosave != Some(true))
                .or(lib.first());
            // Placed among all the player's saves, so an unlisted mission is judged by its %
            // against saves whose chapter is known.
            let mission = last.and_then(|e| e.info.mission.clone());
            let percent = last.and_then(|e| e.info.percent);
            let chapter = last.map(|l| {
                let items: Vec<(String, Option<f64>)> = lib
                    .iter()
                    .map(|e| (e.info.mission.clone().unwrap_or_default(), e.info.percent))
                    .collect();
                let at = lib.iter().position(|e| e.id == l.id).unwrap();
                ch.place_all(&items).swap_remove(at).group
            });
            let sync = match (&ctx, p.sync_id.is_empty()) {
                (Some(c), false) => Some(sync::status(
                    c,
                    &pp,
                    &p.sync_id,
                    running_player.as_deref() == Some(&p.id),
                )),
                (None, false) => Some(sync::Status {
                    state: "unreachable".into(),
                    detail: tr!("main.no_sync_folder_is_set_on").to_string(),
                    ..Default::default()
                }),
                _ => None,
            };
            PlayerCard {
                sync,
                saves: lib.len(),
                data_dir: pp.data().display().to_string(),
                player: p,
                percent,
                mission,
                chapter,
            }
        })
        .collect();
    let kinds = st.kinds.lock().unwrap().clone();
    let installs = cfg
        .installs
        .iter()
        .map(|i| {
            let cache = st.root.resolve(&i.cache_dir);
            let caps = caps::caps(&st.root, i, kinds.kinds.get(&i.kind));
            InstallView {
                problems: run::validate_install(&st.root, &kinds, i),
                warnings: {
                    let mut w = run::install_warnings(&st.root, i);
                    w.extend(libraries::warnings(&st.root, &cfg, &kinds, i));
                    w
                },
                shares_cache_with: cfg
                    .installs
                    .iter()
                    .filter(|o| {
                        o.id != i.id
                            && !i.cache_dir.is_empty()
                            && st.root.resolve(&o.cache_dir) == cache
                    })
                    .map(|o| o.name.clone())
                    .collect(),
                has_schema: {
                    // A list that comes with the layer needs no first start.
                    if let Some(k) = kinds.kinds.get(&i.kind) {
                        layerdata::take_list(&st.root, i, k);
                    }
                    settings::schema_path(&st.root, &i.id).exists()
                },
                dlss5: {
                    let d = dlss5::status(&st.root.resolve(&i.exe));
                    if d.ready {
                        "ready"
                    } else if d.exists {
                        "incomplete"
                    } else {
                        ""
                    }
                    .to_string()
                },
                launch_options: kinds.options_of_version(&i.kind, caps.ver()),
                caps,
                reference: layerdata::reference_ini(&st.root, i).is_file(),
                console_profiles: kinds.console_profiles_for(&i.kind, caps::version_of(&st.root.resolve(&i.exe), &i.name)),
                install: i.clone(),
            }
        })
        .collect();
    Ok(AppView {
        version: env!("CARGO_PKG_VERSION"),
        root: st.root.root.display().to_string(),
        exe_dir: st.root.exe_dir.display().to_string(),
        portable: st.root.portable,
        set_aside: st.root.set_aside(),
        game_exe_found: !cfg.game_dir.is_empty()
            && st
                .root
                .resolve(&cfg.game_dir)
                .join(&cfg.game_exe_name)
                .is_file(),
        players,
        profiles: model::list_profiles(&st.root),
        reshade_profiles: reshade::list(&st.root.root),
        installs,
        kinds: kinds.kinds.keys().cloned().collect(),
        kind_defs: kinds.kinds.clone(),
        type_files: typefiles::view(&st.root, &kinds),
        running: st.run.lock().unwrap().clone(),
        job: st.job.lock().unwrap().clone(),
        running_layers: procs::running_layers(&kinds.process_names()),
        config: cfg,
    })
}

#[tauri::command]
fn save_paths(
    st: S,
    game_dir: String,
    game_exe_name: String,
    players_root: String,
    backup_keep: usize,
    save_manager_dir: String,
    theme: String,
) -> R<()> {
    let mut cfg = st.cfg.lock().unwrap();
    cfg.game_dir = st.root.store(&game_dir);
    cfg.game_exe_name = if game_exe_name.trim().is_empty() {
        "game_scarlett_master.exe".into()
    } else {
        game_exe_name.trim().into()
    };
    cfg.players_root = st.root.store(&players_root);
    cfg.backup_keep = backup_keep.max(1);
    cfg.save_manager_dir = st.root.store(&save_manager_dir);
    cfg.theme = theme;
    e(cfg.save(&st.root))
}

/// Launcher options: FPS in the run view, minimize while playing, checks before Play.
#[tauri::command]
fn save_launcher_options(
    st: S,
    show_fps: bool,
    minimize_while_playing: bool,
    checks_before_play: BTreeMap<String, bool>,
) -> R<()> {
    let mut cfg = st.cfg.lock().unwrap();
    cfg.show_fps = show_fps;
    cfg.minimize_while_playing = minimize_while_playing;
    cfg.checks_before_play = checks_before_play
        .into_iter()
        .filter(|(k, _)| setup::checks().into_iter().any(|c| c.id == k))
        .collect();
    e(cfg.save(&st.root))
}

/// The lines passed to every layer (Options & paths → For every layer).
#[tauri::command]
fn save_global_env(st: S, lines: Vec<store::GlobalVar>) -> R<()> {
    let mut cfg = st.cfg.lock().unwrap();
    cfg.global_env = lines
        .into_iter()
        .map(|mut g| {
            g.line = g.line.trim().to_string();
            g
        })
        .filter(|g| g.line.contains('=') && !g.line.starts_with('='))
        .collect();
    e(cfg.save(&st.root))
}

/// What the layer page shows beside the layer's own fields.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LayerPage {
    /// The layer's own data folder and whether its untouched settings.ini is there.
    data_dir: String,
    reference: Option<String>,
    other_inis: Vec<layerdata::IniFile>,
    /// The layer's env.ini (beside its exe) and what it sets: it wins over Vice Deck's values.
    env_ini: Option<String>,
    env_ini_values: BTreeMap<String, String>,
    /// Options found before (without looking again).
    found: Option<discover::Found>,
    /// Pipelines in the library this layer doesn't know yet (pipeline-library kinds).
    library_missing: usize,
    library_pipelines: usize,
}

#[tauri::command]
fn layer_page(st: S, install_id: String) -> R<LayerPage> {
    let cfg = st.cfg.lock().unwrap().clone();
    let inst = cfg.install(&install_id).cloned().ok_or(tr!("main.add_an_install_first"))?;
    let lib = st
        .kinds
        .lock()
        .unwrap()
        .kinds
        .get(&inst.kind)
        .is_some_and(|k| k.pipeline_library);
    if let Some(k) = st.kinds.lock().unwrap().kinds.get(&inst.kind) {
        layerdata::take_list(&st.root, &inst, k);
    }
    let reference = layerdata::reference_ini(&st.root, &inst);
    let env_ini = layerdata::env_ini(&st.root, &inst);
    Ok(LayerPage {
        data_dir: st.root.layer_data(&inst).display().to_string(),
        reference: reference.is_file().then(|| reference.display().to_string()),
        other_inis: layerdata::other_inis(&st.root, &inst),
        env_ini_values: env_ini.as_deref().map(discover::env_ini_values).unwrap_or_default(),
        env_ini: env_ini.map(|p| p.display().to_string()),
        found: discover::cached(&st.root, &inst),
        library_missing: if lib { pipelines::missing(&st.root, &inst) } else { 0 },
        library_pipelines: if lib { pipelines::library(&st.root).pipelines } else { 0 },
    })
}

/// "Make it again": the layer's own settings.ini goes to `_to_delete`, so the next start in
/// its data folder writes a fresh one.
#[tauri::command]
fn reference_set_aside(st: S, install_id: String) -> R<()> {
    let cfg = st.cfg.lock().unwrap().clone();
    let inst = cfg.install(&install_id).cloned().ok_or(tr!("main.add_an_install_first"))?;
    let f = layerdata::reference_ini(&st.root, &inst);
    if f.is_file() {
        e(util::move_to_delete(&st.root.root, &f))?;
    }
    Ok(())
}

/// Looks for the options a layer has (its docs, its exe, its help); kept per exe.
#[tauri::command]
async fn discover_options(
    st: State<'_, Arc<AppState>>,
    install_id: String,
    again: bool,
) -> R<discover::Found> {
    let st = st.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = st.cfg.lock().unwrap().clone();
        let inst = cfg.install(&install_id).cloned().ok_or(tr!("main.add_an_install_first"))?;
        let kind = st.kinds.lock().unwrap().kinds.get(&inst.kind).cloned().unwrap_or_default();
        e(discover::find(&st.root, &inst, &kind, again))
    })
    .await
    .map_err(|x| x.to_string())?
}

#[tauri::command]
fn pipeline_library(st: S) -> pipelines::Library {
    pipelines::library(&st.root)
}

/// Copies the pipeline library into a layer's cache.
#[tauri::command]
async fn pipeline_seed(st: State<'_, Arc<AppState>>, install_id: String) -> R<usize> {
    let st = st.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = st.cfg.lock().unwrap().clone();
        let inst = cfg.install(&install_id).cloned().ok_or(tr!("main.add_an_install_first"))?;
        let n = e(pipelines::seed(&st.root, &inst))?;
        log(&st.root, &format!("pipeline library copied into {}: {n} new", inst.name));
        Ok(n)
    })
    .await
    .map_err(|x| x.to_string())?
}

/// Adds what every layer found so far to the library (normally done after each run).
#[tauri::command]
async fn pipeline_collect_all(st: State<'_, Arc<AppState>>) -> R<usize> {
    let st = st.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = st.cfg.lock().unwrap().clone();
        let kinds = st.kinds.lock().unwrap().clone();
        let mut n = 0;
        for i in &cfg.installs {
            if kinds.kinds.get(&i.kind).is_some_and(|k| k.pipeline_library) {
                n += e(pipelines::collect(&st.root, i))?;
            }
        }
        Ok(n)
    })
    .await
    .map_err(|x| x.to_string())?
}

#[tauri::command]
async fn portable_plan(st: State<'_, Arc<AppState>>) -> R<portable::Plan> {
    let st = st.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = st.cfg.lock().unwrap().clone();
        let ids: Vec<String> = cfg.installs.iter().map(|i| i.id.clone()).collect();
        let kinds = st.kinds.lock().unwrap().clone();
        Ok(portable::plan(&st.root, &cfg, libraries::for_copy(&st.root, &cfg, &kinds, &ids)))
    })
    .await
    .map_err(|x| x.to_string())?
}

/// Makes a portable copy; `portable-progress` events say how far it is.
#[tauri::command]
async fn portable_make(
    app: tauri::AppHandle,
    st: State<'_, Arc<AppState>>,
    mut req: portable::Request,
) -> R<String> {
    let st = st.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = st.cfg.lock().unwrap().clone();
        let kinds = st.kinds.lock().unwrap().clone();
        let ids: Vec<String> = req.layers.iter().map(|l| l.id.clone()).collect();
        req.shared = libraries::for_copy(&st.root, &cfg, &kinds, &ids);
        let mut last = std::time::Instant::now();
        let mut tick = |p: portable::Progress| {
            if last.elapsed().as_millis() >= 200 || p.done == p.total {
                last = std::time::Instant::now();
                let _ = tauri::Emitter::emit(&app, "portable-progress", p);
            }
        };
        let _g = st.busy.lock().unwrap();
        e(portable::make(&st.root, &cfg, &req, &mut tick)).map(|p| p.display().to_string())
    })
    .await
    .map_err(|x| x.to_string())?
}

/// Copies of a component's file found on this PC (Frame Warp's DLL).
#[tauri::command]
async fn find_component_files(st: State<'_, Arc<AppState>>, component: String) -> R<Vec<setup::FoundFile>> {
    let st = st.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = st.cfg.lock().unwrap().clone();
        Ok(setup::find_component(&st.root, &cfg.installs, &component))
    })
    .await
    .map_err(|x| x.to_string())?
}

/// Puts a file where the layer looks for the component.
#[tauri::command]
fn import_component_file(st: S, install_id: String, component: String, path: String) -> R<String> {
    let cfg = st.cfg.lock().unwrap().clone();
    let inst = cfg.install(&install_id).cloned().ok_or(tr!("main.add_an_install_first"))?;
    // A library this layer shares: the file goes to the libraries folder, if it is the right one.
    let library = setup::runtimes().components.into_iter().find(|c| c.id == component).map(|c| c.library);
    if library.is_some_and(|l| libraries::is_shared(&inst, &l)) {
        let dir = libraries::dir(&st.root, &cfg);
        let r = e(libraries::add_files(&st.root, &dir, &[PathBuf::from(&path)]))?;
        if let Some(name) = r.refused.first() {
            return Err(tr!("libraries.refused", names = name));
        }
        return Ok(dir.display().to_string());
    }
    let dest = e(setup::import_component_file(&inst, &st.root, &component, Path::new(&path)))?;
    log(&st.root, &format!("{component} file for {}: {}", inst.name, dest.display()));
    Ok(dest.display().to_string())
}

/// Replaces the copies beside the exe that differ from the chosen folder's files.
#[tauri::command]
fn replace_file_copies(st: S, install_id: String, component: String) -> R<usize> {
    let cfg = st.cfg.lock().unwrap().clone();
    let inst = cfg.install(&install_id).cloned().ok_or(tr!("main.add_an_install_first"))?;
    e(setup::replace_copies(&inst, &st.root, &component))
}

/// A run's frame-rate details (kept beside its log).
#[tauri::command]
fn perf_details(log: String) -> R<Option<perf::Details>> {
    let p = PathBuf::from(log).with_extension("perf.json");
    Ok(util::read_json(&p).ok())
}

/// One past session with its frame-rate details, for Saves → Sessions.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Session {
    log: String,
    time: String,
    details: perf::Details,
}

#[tauri::command]
fn perf_sessions(st: S, player_id: String) -> R<Vec<Session>> {
    let cfg = st.cfg.lock().unwrap().clone();
    let pp = model::PlayerPaths::new(&cfg.players_root(&st.root), &player_id);
    let mut v: Vec<Session> = std::fs::read_dir(pp.logs())
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.to_string_lossy().ends_with(".perf.json"))
                .filter_map(|p| {
                    let details: perf::Details = util::read_json(&p).ok()?;
                    let name = p.file_name()?.to_string_lossy().into_owned();
                    let log = p.with_file_name(name.trim_end_matches(".perf.json").to_string() + ".log");
                    Some(Session {
                        time: name.trim_start_matches("run-").trim_end_matches(".perf.json").to_string(),
                        log: log.display().to_string(),
                        details,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| b.time.cmp(&a.time));
    v.truncate(50);
    Ok(v)
}

#[tauri::command]
fn save_install(
    app: tauri::AppHandle,
    st: S,
    mut install: Install,
    make_default: bool,
) -> R<Install> {
    for f in [
        &mut install.exe,
        &mut install.cache_dir,
        &mut install.shader_replace,
        &mut install.dlss_path,
        &mut install.streamline_dir,
        &mut install.sdl_path,
        &mut install.dlss5_dir,
        &mut install.data_dir,
        &mut install.own_log,
    ] {
        *f = st.root.store(f);
    }
    for v in install.file_dirs.values_mut() {
        *v = st.root.store(v);
    }
    install.file_dirs.retain(|_, v| !v.trim().is_empty());
    install.file_copy.retain(|_, v| !v.trim().is_empty());
    install.found_env.retain(|k, v| !k.trim().is_empty() && !v.trim().is_empty());
    for m in install.ini_values.values_mut() {
        m.retain(|_, v| !v.trim().is_empty());
    }
    install.ini_values.retain(|_, m| !m.is_empty());
    install.args = install.args.iter().flat_map(|a| run::split_args(a)).collect();
    install.game_args = install.game_args.iter().flat_map(|a| run::split_args(a)).collect();
    install.extra_env.retain(|l| !l.trim().is_empty());
    if let Some(a) = install.args.iter().find(|a| {
        let f = a.split('=').next().unwrap_or("");
        f == "--execute" || f == "--console" || f == "--"
    }) {
        return Err(tr!("main.argument_set_by_vice_deck", arg = a));
    }
    let problems = run::validate_install(&st.root, &st.kinds.lock().unwrap(), &install);
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    let mut cfg = st.cfg.lock().unwrap();
    // Sharing is switched by its own buttons (`libraries_use`). A layer that is new here starts
    // with every library its type can share.
    install.libraries = match cfg.installs.iter().find(|i| i.id == install.id) {
        Some(was) => was.libraries.clone(),
        None if cfg.installs.iter().any(|i| st.root.resolve(&i.exe) == st.root.resolve(&install.exe)) => BTreeMap::new(),
        None => {
            let version = caps::version_of(&st.root.resolve(&install.exe), &install.name);
            st.kinds
                .lock()
                .unwrap()
                .for_version(&install.kind, version)
                .map(|k| libraries::all_shared(&k).into_iter().filter(|(id, _)| !libraries::adds_to_a_used_layer(&st.root, &k, &install, id)).collect())
                .unwrap_or_default()
        }
    };
    if install.id.is_empty() {
        let base = util::slugify(&install.name);
        let mut id = base.clone();
        let mut n = 2;
        while cfg.installs.iter().any(|i| i.id == id) {
            id = format!("{base}-{n}");
            n += 1;
        }
        install.id = id;
    }
    match cfg.installs.iter_mut().find(|i| i.id == install.id) {
        Some(i) => *i = install.clone(),
        None => cfg.installs.push(install.clone()),
    }
    if make_default || cfg.default_install.is_empty() {
        cfg.default_install = install.id.clone();
    }
    e(cfg.save(&st.root))?;
    drop(cfg);
    probe_layers(app, st.inner().clone());
    Ok(install)
}

#[tauri::command]
fn remove_install(st: S, id: String) -> R<()> {
    let mut cfg = st.cfg.lock().unwrap();
    cfg.installs.retain(|i| i.id != id);
    if cfg.default_install == id {
        cfg.default_install = cfg
            .installs
            .first()
            .map(|i| i.id.clone())
            .unwrap_or_default();
    }
    e(cfg.save(&st.root))
}

#[tauri::command]
fn set_default_install(st: S, id: String) -> R<()> {
    let mut cfg = st.cfg.lock().unwrap();
    cfg.default_install = id;
    e(cfg.save(&st.root))
}

/// Installs inside `folder`, or (with no folder) in the folders next to the launcher, up to three
/// levels up. Exes already in the list are left out.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct FindProgress {
    done: usize,
    total: usize,
    folder: String,
}

/// Installs in a folder, or (no folder) beside the launcher: one level, or two with `wider`
/// (remembered). Sends `find-progress` per folder. Installs already listed come back `known`.
#[tauri::command]
async fn find_installs(
    app: tauri::AppHandle,
    st: State<'_, Arc<AppState>>,
    folder: Option<String>,
    wider: Option<bool>,
) -> R<Vec<detect::Detected>> {
    use tauri::Emitter;
    let st = st.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let known: Vec<String> = st
            .cfg
            .lock()
            .unwrap()
            .installs
            .iter()
            .map(|i| st.root.resolve(&i.exe).display().to_string().to_lowercase())
            .collect();
        let kinds = st.kinds.lock().unwrap().clone();
        let dirs = match folder.filter(|f| !f.trim().is_empty()) {
            Some(f) => {
                let f = PathBuf::from(f.trim());
                if !f.is_dir() {
                    return Err(tr!("main.isn_t_a_folder", a0 = f.display()));
                }
                vec![f]
            }
            None => {
                let wider = match wider {
                    Some(w) => {
                        let mut cfg = st.cfg.lock().unwrap();
                        if cfg.find_installs_wider != w {
                            cfg.find_installs_wider = w;
                            let _ = cfg.save(&st.root);
                        }
                        w
                    }
                    None => st.cfg.lock().unwrap().find_installs_wider,
                };
                detect::candidate_dirs(&kinds, &st.root.exe_dir, wider)
            }
        };
        let total = dirs.len();
        let mut out: Vec<detect::Detected> = vec![];
        for (n, d) in dirs.iter().enumerate() {
            let _ = app.emit(
                "find-progress",
                FindProgress {
                    done: n,
                    total,
                    folder: d.display().to_string(),
                },
            );
            for mut found in detect::detect(&kinds, d) {
                let k = found.install.exe.to_lowercase();
                if out.iter().any(|o| o.install.exe.to_lowercase() == k) {
                    continue;
                }
                found.known = known.contains(&k);
                out.push(found);
            }
        }
        let _ = app.emit(
            "find-progress",
            FindProgress {
                done: total,
                total,
                folder: String::new(),
            },
        );
        Ok(out)
    })
    .await
    .map_err(|x| x.to_string())?
}

/// What a downloaded release zip holds, and where it would be unpacked.
#[tauri::command]
async fn layer_zip_inspect(st: State<'_, Arc<AppState>>, zip: String) -> R<layerzip::Contents> {
    let st = st.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let set = st.cfg.lock().unwrap().imported_layers_dir.clone();
        let folder = if set.trim().is_empty() { st.root.root.join("imported-layers") } else { st.root.resolve(&set) };
        let kinds = st.kinds.lock().unwrap().clone();
        e(layerzip::inspect(&kinds, Path::new(&zip), &folder))
    })
    .await
    .map_err(|x| x.to_string())?
}

/// Unpacks it into a new folder (`unpack-progress` events) and gives that folder back; the
/// layer in it is found with `find_installs`.
#[tauri::command]
async fn layer_zip_unpack(app: tauri::AppHandle, st: State<'_, Arc<AppState>>, zip: String, folder: String, name: String) -> R<String> {
    let st = st.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut last = u64::MAX;
        let into = PathBuf::from(folder.trim());
        let dir = e(layerzip::unpack(Path::new(&zip), &into, &name, |done, total, file| {
            let part = done * 100 / total.max(1);
            if part != last {
                last = part;
                let p = FindProgress { done: done as usize, total: total as usize, folder: file.display().to_string() };
                let _ = tauri::Emitter::emit(&app, "unpack-progress", p);
            }
        }))?;
        let mut cfg = st.cfg.lock().unwrap();
        cfg.imported_layers_dir = if into == st.root.root.join("imported-layers") { String::new() } else { st.root.store(&into.display().to_string()) };
        let _ = cfg.save(&st.root);
        log(&st.root, &format!("layer zip unpacked: {}", dir.display()));
        Ok(dir.display().to_string())
    })
    .await
    .map_err(|x| x.to_string())?
}

// ---------- players ----------

#[tauri::command]
fn create_player(st: S, name: String) -> R<Player> {
    let cfg = st.cfg.lock().unwrap().clone();
    let p = e(model::create_player(&st.root, &cfg, &name))?;
    let mut c = st.cfg.lock().unwrap();
    if c.current_player.is_empty() {
        c.current_player = p.id.clone();
        e(c.save(&st.root))?;
    }
    Ok(p)
}

#[tauri::command]
fn update_player(st: S, player: Player) -> R<String> {
    let pr = players_root(&st);
    let mut cur = e(model::load_player(&pr, &player.id))?;
    cur.name = player.name;
    cur.color = player.color;
    cur.profile = player.profile;
    cur.install = player.install;
    cur.console = player.console;
    cur.locked = player.locked;
    cur.overrides = player.overrides;
    let turned_on = player.copy_to_save_manager && !cur.copy_to_save_manager;
    cur.copy_to_save_manager = player.copy_to_save_manager;
    let larp_on = player.sync_larp_folder && !cur.sync_larp_folder;
    cur.sync_larp_folder = player.sync_larp_folder;
    cur.options = player.options;
    cur.mods = player.mods;
    e(model::save_player(&pr, &cur))?;
    if larp_on {
        let _g = st.busy.lock().unwrap();
        let pp = PlayerPaths::new(&pr, &cur.id);
        let pulled = e(larpdir::pull_here(&pp))?;
        let r = e(larpdir::push_here(&pp))?;
        log(&st.root, &format!("larp's folder for {}: {r}", cur.name));
        let kept = if pulled > 0 {
            tr!("main.saves_that_were_only_in_larp", pulled = pulled)
        } else {
            String::new()
        };
        return Ok(format!("{r}{kept}"));
    }
    if turned_on {
        // Bring the save manager's library up to date now, not only after the next session.
        let cfg = st.cfg.lock().unwrap().clone();
        let _g = st.busy.lock().unwrap();
        let n = copy_to_save_manager(&st, &cfg, &cur, &PlayerPaths::new(&pr, &cur.id));
        return Ok(tr!("main.saves_copied_to_the_save_manager", n = n));
    }
    Ok(String::new())
}

#[tauri::command]
fn select_player(st: S, id: String) -> R<()> {
    let mut c = st.cfg.lock().unwrap();
    c.current_player = id;
    e(c.save(&st.root))
}

#[tauri::command]
fn delete_player(st: S, id: String, confirm_name: String) -> R<String> {
    e(assert_quiet(&st))?;
    let pr = players_root(&st);
    let p = e(model::load_player(&pr, &id))?;
    if confirm_name.trim() != p.name {
        return Err(tr!("main.type_the_player_s_name_to", name = p.name));
    }
    let dest = e(util::move_to_delete(
        &st.root.root,
        &PlayerPaths::new(&pr, &id).dir,
    ))?;
    let mut c = st.cfg.lock().unwrap();
    if c.current_player == id {
        c.current_player.clear();
        e(c.save(&st.root))?;
    }
    Ok(dest.display().to_string())
}

// ---------- profiles and settings ----------

#[tauri::command]
fn save_profile(st: S, mut profile: Profile, make_default: bool) -> R<Profile> {
    e(model::save_profile(&st.root, &mut profile))?;
    let mut c = st.cfg.lock().unwrap();
    if make_default || c.default_profile.is_empty() {
        c.default_profile = profile.id.clone();
        e(c.save(&st.root))?;
    }
    Ok(profile)
}

#[tauri::command]
fn delete_profile(st: S, id: String) -> R<()> {
    let p = model::profiles_dir(&st.root).join(format!("{id}.json"));
    e(util::move_to_delete(&st.root.root, &p))?;
    let mut c = st.cfg.lock().unwrap();
    if c.default_profile == id {
        c.default_profile.clear();
        e(c.save(&st.root))?;
    }
    Ok(())
}

#[tauri::command]
fn profile_presets() -> Vec<presets::Preset> {
    presets::all()
}

/// A new settings profile from a built-in preset.
#[tauri::command]
fn profile_from_preset(st: S, preset_id: String, name: String) -> R<Profile> {
    let Some(pr) = presets::all().into_iter().find(|p| p.id == preset_id) else {
        return Err(tr!("main.no_preset", preset_id = preset_id));
    };
    let mut p = Profile {
        version: 1,
        name: if name.trim().is_empty() {
            pr.name.to_string()
        } else {
            name
        },
        values: pr.values,
        options: pr.options,
        about: tr!("main.from_the_preset", name = pr.name),
        ..Default::default()
    };
    e(model::save_profile(&st.root, &mut p))?;
    Ok(p)
}

/// The settings.ini files other installs and layers wrote: under the launcher's folder and the
/// one above it, each install's folder, larp's own data folder and the players' data folders.
#[tauri::command]
async fn find_settings_files(st: S<'_>, extra: Option<String>) -> R<Vec<presets::Found>> {
    let cfg = st.cfg.lock().unwrap().clone();
    let mut bases: Vec<PathBuf> = vec![];
    if let Some(x) = extra.filter(|x| !x.trim().is_empty()) {
        bases.push(PathBuf::from(x));
    } else {
        bases.push(st.root.root.clone());
        if let Some(up) = st.root.exe_dir.parent() {
            bases.push(up.to_path_buf());
        }
        for i in &cfg.installs {
            if let Some(d) = st.root.resolve(&i.exe).parent() {
                bases.push(d.to_path_buf());
            }
        }
        if let Ok(l) = std::env::var("LOCALAPPDATA") {
            let mut seen = vec![];
            for k in st.kinds.lock().unwrap().kinds.values() {
                let d = k
                    .default_data_parts()
                    .iter()
                    .fold(PathBuf::from(&l), |p, s| p.join(s));
                if !seen.contains(&d) {
                    seen.push(d.clone());
                    bases.push(d);
                }
            }
        }
        bases.push(cfg.players_root(&st.root));
    }
    tauri::async_runtime::spawn_blocking(move || presets::find(&bases))
        .await
        .map_err(|x| x.to_string())
}

/// A ReShade profile: empty, from a folder holding a ReShade.ini, or from a zip.
#[tauri::command]
fn reshade_create(st: S, name: String, from: Option<String>) -> R<reshade::View> {
    let from = from.filter(|f| !f.trim().is_empty()).map(PathBuf::from);
    let about = from
        .as_ref()
        .map(|f| tr!("main.imported_from", a0 = f.display()))
        .unwrap_or_default();
    e(reshade::create(
        &st.root.root,
        &name,
        &about,
        from.as_deref(),
    ))
}

/// A ReShade profile from the ReShade setup a player's DLSS 5 runs use now (the add-on's tuning
/// included): the ReShade.ini changed last of the places DLSS 5 puts ReShade.
#[tauri::command]
fn reshade_from_dlss5(st: S, player_id: String, name: String) -> R<reshade::View> {
    let (player, _, _, exe) = e(dlss5_parts(&st, &player_id))?;
    let pp = PlayerPaths::new(&players_root(&st), &player.id);
    let newest = [dlss5::reshade_dir(&exe), mods::install_dir(&exe), pp.mods()]
        .into_iter()
        .filter(|d| d.join("ReShade.ini").is_file())
        .max_by_key(|d| {
            std::fs::metadata(d.join("ReShade.ini"))
                .and_then(|m| m.modified())
                .ok()
        });
    let Some(src) = newest else {
        return Err(tr!("main.no_reshade_ini_where_dlss_5").to_string());
    };
    e(reshade::create(
        &st.root.root,
        &name,
        &tr!("main.from_the_dlss_5_setup_in", a0 = src.display()),
        Some(&src),
    ))
}

#[tauri::command]
fn reshade_duplicate(st: S, id: String, name: String) -> R<reshade::View> {
    e(reshade::duplicate(&st.root.root, &id, &name))
}

#[tauri::command]
fn reshade_rename(st: S, id: String, name: String) -> R<()> {
    e(reshade::rename(&st.root.root, &id, &name))
}

/// Moved to _to_delete; settings profiles that used it are left pointing at nothing (a run
/// then says so).
#[tauri::command]
fn reshade_remove(st: S, id: String) -> R<()> {
    e(reshade::remove(&st.root.root, &id)).map(|_| ())
}

#[tauri::command]
fn reshade_add(st: S, id: String, what: String, files: Vec<String>) -> R<String> {
    let files: Vec<PathBuf> = files.into_iter().map(PathBuf::from).collect();
    let n = e(reshade::add(&st.root.root, &id, &what, &files))?;
    Ok(tr!("main.files_added", n = n))
}

#[tauri::command]
fn reshade_set_addon(st: S, id: String, name: String, on: bool) -> R<()> {
    e(reshade::set_addon(&st.root.root, &id, &name, on))
}

#[tauri::command]
fn reshade_set_fast_start(st: S, id: String, on: bool) -> R<()> {
    e(reshade::set_fast_start(&st.root.root, &id, on))
}

#[tauri::command]
fn reshade_set_preset(st: S, id: String, file: String) -> R<()> {
    e(reshade::set_preset(&st.root.root, &id, &file))
}

#[tauri::command]
fn reshade_export(st: S, id: String, to: String) -> R<()> {
    e(reshade::export(&st.root.root, &id, Path::new(&to)))
}

/// The folder to open for a profile: the profile itself, or its Shaders, Textures or Addons.
#[tauri::command]
fn reshade_folder(st: S, id: String, sub: String) -> R<String> {
    let base = reshade::dir(&st.root.root, &id);
    let d = match sub.as_str() {
        "" => base,
        "shaders" => base.join("Shaders"),
        "textures" => base.join("Textures"),
        "addons" => base.join("Addons"),
        _ => return Err(tr!("main.unknown_folder", sub = sub)),
    };
    std::fs::create_dir_all(&d).map_err(|x| x.to_string())?;
    Ok(d.display().to_string())
}

/// Turn a settings.ini into a profile (values only; `default` values are left out).
#[tauri::command]
fn import_profile(st: S, name: String, path: String) -> R<Profile> {
    let text = e(util::read_text(Path::new(&path)))?;
    let values: BTreeMap<String, String> = ini::read_values(&text)
        .into_iter()
        .filter(|(_, v)| v != "default")
        .collect();
    let mut p = Profile {
        version: 1,
        name,
        values,
        about: tr!("main.imported_from_2", path = path),
        ..Default::default()
    };
    e(model::save_profile(&st.root, &mut p))?;
    Ok(p)
}

#[tauri::command]
fn get_schema(st: S, install_id: String) -> R<Option<ini::Schema>> {
    let cfg = st.cfg.lock().unwrap().clone();
    let Some(inst) = cfg.install(&install_id) else {
        return Ok(None);
    };
    Ok(settings::load(&st.root, inst).map(|mut s| {
        s.template.clear();
        s
    }))
}

/// Where a layer started on its own keeps its data: `data\` beside its exe when that folder
/// exists (a portable layer), else the kind's folder under `%LOCALAPPDATA%` (`larp\data` for
/// larp and VODKA, `darner\data`, `leonida\data`, `victory\data`...), as the layers decide it.
fn layer_default_data(
    exe: &Path,
    local_app_data: Option<PathBuf>,
    parts: &[String],
) -> Option<PathBuf> {
    let beside = exe.parent()?.join("data");
    if beside.is_dir() {
        return Some(beside);
    }
    if parts.is_empty() {
        return None;
    }
    local_app_data.map(|l| parts.iter().fold(l, |p, s| p.join(s)))
}

/// The kind's default data folder under %LOCALAPPDATA% when it is that layer's own; empty when
/// it is shared with other kinds and named after another (VODKA's default is larp's own
/// `larp\data`, whose settings.ini larp writes): the user then picks the layer's file.
fn own_default_data(kinds: &kinds::Kinds, kind: &str) -> Vec<String> {
    let Some(k) = kinds.kinds.get(kind) else {
        return vec![];
    };
    let parts = k.default_data_parts();
    let shared = kinds
        .kinds
        .iter()
        .any(|(n, o)| n != kind && o.default_data_parts() == parts);
    let named_after_it = parts.first().is_some_and(|p| p.eq_ignore_ascii_case(kind));
    if shared && !named_after_it {
        vec![]
    } else {
        parts
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct DefaultIni {
    path: String,
    exists: bool,
}

/// The settings.ini in the layer's own default data folder (the layer writes it on first run).
#[tauri::command]
fn update_inspect(zip: String) -> R<update::Info> {
    e(update::inspect(Path::new(&zip), env!("CARGO_PKG_VERSION")))
}

/// Puts a checked release zip's files in place, starts the new exe and closes this one.
#[tauri::command]
fn update_apply(app: tauri::AppHandle, st: S, zip: String) -> R<()> {
    if let Some(r) = st.run.lock().unwrap().clone() {
        return Err(tr!(
            "main.is_running_close_the_game_first",
            running = r.install_name
        )
        .to_string());
    }
    let exe = e(update::apply(
        Path::new(&zip),
        &st.root.exe_dir,
        env!("CARGO_PKG_VERSION"),
        &util::now_stamp(),
    ))?;
    e(std::process::Command::new(&exe)
        .current_dir(&st.root.exe_dir)
        .spawn()
        .with_context(|| tr!("io.starting", path = exe.display())))?;
    app.exit(0);
    Ok(())
}

/// NVIDIA's shader cache, by program, with the layers seen writing each.
#[tauri::command]
fn dxcache_view(st: S) -> R<dxcache::View> {
    let dir = dxcache::dir().ok_or(tr!("dxcache.no_localappdata"))?;
    Ok(dxcache::view(&st.root.root, &dir))
}

/// Moves the chosen programs' shader cache files to NVIDIA\_to_delete (never while a game runs).
#[tauri::command]
fn dxcache_clear(st: S, prefixes: Vec<String>) -> R<String> {
    if let Some(r) = st.run.lock().unwrap().clone() {
        return Err(tr!(
            "main.is_running_close_the_game_first",
            running = r.install_name
        )
        .to_string());
    }
    let running = procs::running_layers(&st.kinds.lock().unwrap().process_names());
    if !running.is_empty() {
        return Err(tr!("dxcache.layer_running", running = running.join(", ")).to_string());
    }
    let dir = dxcache::dir().ok_or(tr!("dxcache.no_localappdata"))?;
    let (dest, n) = e(dxcache::clear(&dir, &prefixes))?;
    log(
        &st.root,
        &format!(
            "shader cache: moved {n} files of {} to {}",
            prefixes.join(", "),
            dest.display()
        ),
    );
    Ok(tr!("dxcache.moved", n = n, dest = dest.display()).to_string())
}

#[tauri::command]
fn default_settings_ini(st: S, install_id: String) -> R<Option<DefaultIni>> {
    let cfg = st.cfg.lock().unwrap().clone();
    let inst = cfg
        .install(&install_id)
        .ok_or(tr!("main.no_such_install"))?;
    let lad = std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let parts = own_default_data(&st.kinds.lock().unwrap(), &inst.kind);
    let exe = st.root.resolve(&inst.exe);
    Ok(layer_default_data(&exe, lad, &parts).map(|d| {
        let p = d.join(store::TITLE_ID).join("settings.ini");
        DefaultIni {
            exists: p.is_file(),
            path: p.display().to_string(),
        }
    }))
}

#[tauri::command]
fn set_schema_source(st: S, install_id: String, path: String) -> R<usize> {
    let cfg = st.cfg.lock().unwrap().clone();
    let inst = cfg
        .install(&install_id)
        .ok_or(tr!("main.no_such_install"))?;
    Ok(e(settings::set_source(&st.root, inst, Path::new(&path)))?
        .keys
        .len())
}

/// Spec 6.4 after exit: keep a changed key for the player, save it to their profile, or discard it.
#[tauri::command]
fn resolve_setting(
    st: S,
    player_id: String,
    key: String,
    value: Option<String>,
    action: String,
) -> R<()> {
    let cfg = st.cfg.lock().unwrap().clone();
    let pr = cfg.players_root(&st.root);
    let mut p = e(model::load_player(&pr, &player_id))?;
    match action.as_str() {
        "keep" => {
            match value {
                Some(v) => p.overrides.insert(key, v),
                None => p.overrides.remove(&key),
            };
            e(model::save_player(&pr, &p))
        }
        "profile" => {
            let pid = if p.profile.is_empty() {
                cfg.default_profile.clone()
            } else {
                p.profile.clone()
            };
            let mut prof = model::list_profiles(&st.root)
                .into_iter()
                .find(|x| x.id == pid)
                .ok_or(tr!("main.the_player_has_no_profile_to"))?;
            match value {
                Some(v) if v != "default" => prof.values.insert(key.clone(), v),
                _ => prof.values.remove(&key),
            };
            p.overrides.remove(&key);
            e(model::save_profile(&st.root, &mut prof))?;
            e(model::save_player(&pr, &p))
        }
        _ => Ok(()), // discard: the launcher rewrites settings.ini before the next launch
    }
}

// ---------- launching ----------

fn launch_parts(
    st: &AppState,
    player_id: Option<String>,
    install_id: Option<String>,
) -> Result<(Player, Install, kinds::Kind)> {
    let cfg = st.cfg.lock().unwrap().clone();
    let pid = player_id
        .filter(|s| !s.is_empty())
        .unwrap_or(cfg.current_player.clone());
    if pid.is_empty() {
        bail!(tr!("main.pick_a_player_first"));
    }
    let player = model::load_player(&cfg.players_root(&st.root), &pid)?;
    let kinds = st.kinds.lock().unwrap();
    parts_for(&st.root, &cfg, &kinds, player, install_id)
}

/// The player, layer and type of a start, with the settings profile's launch options and the
/// shared libraries put into the layer.
fn parts_for(
    root: &Root,
    cfg: &Config,
    kinds: &kinds::Kinds,
    player: Player,
    install_id: Option<String>,
) -> Result<(Player, Install, kinds::Kind)> {
    let iid = install_id
        .filter(|s| !s.is_empty())
        .or(Some(player.install.clone()).filter(|s| !s.is_empty()))
        .unwrap_or(cfg.default_install.clone());
    let Some(mut inst) = cfg.install(&iid).cloned() else {
        bail!(tr!("main.no_install_selected_add_one_under"))
    };
    // DLSS 5 and its ReShade setup come from the player or their settings profile, else off:
    // the install's own DLSS 5 choice no longer turns it on.
    inst.options.remove("dlss5");
    inst.options.remove(run::RESHADE_KEY);
    // The player's settings profile sits between the install and the player.
    if let (Some(p), _) = model::effective(root, cfg, &player) {
        for (k, v) in p.options {
            if !v.is_empty() {
                inst.options.insert(k, v);
            }
        }
        if !p.reshade.is_empty() {
            inst.options.insert(run::RESHADE_KEY.into(), p.reshade);
        }
    }
    // A profile's console sits between the install's and the player's own.
    if let Some(c) = inst.options.remove(model::CONSOLE_KEY) {
        if !c.is_empty() {
            inst.console = c;
        }
    }
    let version = caps::version_of(&root.resolve(&inst.exe), &inst.name);
    let Some(kind) = kinds.for_version(&inst.kind, version) else {
        bail!(tr!("main.unknown_kind", kind = inst.kind))
    };
    libraries::effective(root, cfg, &kind, &mut inst);
    Ok((player, inst, kind))
}

/// The console value in effect: the player's own, else the install's (a settings profile's
/// is put there by `launch_parts`).
fn console_value(player: &Player, install: &Install) -> String {
    // A value that isn't a console (PS5 Pro, saved before it became a preset) counts as unset.
    let real = |c: &str| matches!(c, "series-x" | "series-s");
    if real(&player.console) {
        player.console.clone()
    } else if real(&install.console) {
        install.console.clone()
    } else {
        String::new()
    }
}

#[tauri::command]
fn play(
    app: tauri::AppHandle,
    st: S,
    player_id: Option<String>,
    install_id: Option<String>,
) -> R<run::RunInfo> {
    e(no_job(&st))?;
    let (player, install, kind) = e(launch_parts(&st, player_id, install_id))?;
    let cfg = st.cfg.lock().unwrap().clone();
    let console = console_value(&player, &install);
    let (mode, args, extra_env) = e(run::tool_start(&kind, &cfg, &st.root, &console, "play", false))?;
    let shared = if player.sync_id.is_empty() {
        None
    } else {
        let (ctx, p, pp) = e(synced(&st, &player.id))?;
        e(sync::check_prepared(&ctx, &pp, &p.sync_id))?;
        Some((ctx, p.sync_id))
    };
    let r = run::start(
        app,
        st.inner().clone(),
        run::Launch {
            mode,
            install,
            kind,
            player,
            args,
            extra_env,
            idle: cfg.minimize_while_playing,
            ended: None,
        },
    );
    if r.is_err() {
        if let Some((ctx, id)) = shared {
            sync::release_lock(&ctx, &id);
        }
    }
    e(r)
}

/// Preload, Translate shaders or Show active paths (spec 7.2, 15.2).
#[tauri::command]
fn tool(
    app: tauri::AppHandle,
    st: S,
    tool: String,
    player_id: Option<String>,
    install_id: Option<String>,
) -> R<run::RunInfo> {
    e(no_job(&st))?;
    // The settings-list start ("reference") needs a layer only, not a player.
    let parts = match launch_parts(&st, player_id, install_id.clone()) {
        Err(_) if tool == "reference" => {
            let cfg = st.cfg.lock().unwrap().clone();
            let mut inst = install_id
                .and_then(|id| cfg.install(&id).cloned())
                .ok_or(tr!("main.no_install_selected_add_one_under"))?;
            let kind = st.kinds.lock().unwrap().kinds.get(&inst.kind).cloned().unwrap_or_default();
            libraries::effective(&st.root, &cfg, &kind, &mut inst);
            Ok((Player::default(), inst, kind))
        }
        r => r,
    };
    let (player, install, kind) = e(parts)?;
    let cfg = st.cfg.lock().unwrap().clone();
    let console = console_value(&player, &install);
    let takes_console = tool.starts_with("translate")
        && kind.translate_capabilities.is_some()
        && caps::probe(&st.root, &st.root.resolve(&install.exe), &kind).console_flag;
    let (mode, args, extra_env) =
        e(run::tool_start(&kind, &cfg, &st.root, &console, &tool, takes_console))?;
    e(run::start(
        app,
        st.inner().clone(),
        run::Launch {
            mode,
            install,
            kind,
            player,
            args,
            extra_env,
            idle: false,
            ended: None,
        },
    ))
}

/// The layer, player and console a preparation is for.
fn prepare_subject(st: &AppState, player_id: String, install_id: String) -> Result<prepare::Subject> {
    let (player, inst, mut kind) = launch_parts(st, Some(player_id), Some(install_id))?;
    caps::without_missing(&st.root, &st.root.resolve(&inst.exe), &mut kind);
    let console = console_value(&player, &inst);
    Ok(prepare::Subject { inst, kind, player, console })
}

/// Whether a layer is ready to play, and what changed since it was. Off the main thread: it reads
/// the exe and asks Windows for the card.
#[tauri::command]
async fn prepare_status(st: State<'_, Arc<AppState>>, player_id: String, install_id: String) -> R<prepare::Status> {
    let st = st.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = e(prepare_subject(&st, player_id, install_id))?;
        Ok(prepare::status(&st, &s))
    })
    .await
    .map_err(|x| x.to_string())?
}

#[tauri::command]
fn prepare_start(app: tauri::AppHandle, st: S, player_id: String, install_id: String, choice: String) -> R<prepare::Job> {
    let s = e(prepare_subject(&st, player_id, install_id))?;
    e(prepare::start(app, st.inner().clone(), s, choice))
}

/// Between two steps of a preparation nothing runs, but nothing else may start.
fn no_job(st: &AppState) -> Result<()> {
    if st.job.lock().unwrap().as_ref().is_some_and(|j| j.ok.is_none()) {
        bail!(tr!("prepare.already_running"));
    }
    Ok(())
}

/// The Running tab's Live log switch (and the window being restored or minimized during a
/// minimized game). Off: nothing reads the game's lines until it exits.
#[tauri::command]
fn set_live_log(app: tauri::AppHandle, st: S, on: bool) -> R<()> {
    st.live_log.store(on, std::sync::atomic::Ordering::Relaxed);
    if let Some(r) = st.run.lock().unwrap().as_mut() {
        r.live = on;
    }
    let _ = tauri::Emitter::emit(&app, "run-live", on);
    Ok(())
}

#[tauri::command]
fn stop(st: S, force: bool) -> R<()> {
    // A preparation starts no later step, also when none is running this moment.
    if let Some(j) = st.job.lock().unwrap().as_mut() {
        j.stopping = true;
    }
    let Some(r) = st.run.lock().unwrap().clone() else {
        return Ok(());
    };
    if force {
        run::terminate(r.pid)
    } else {
        run::close_gracefully(r.pid)
    }
    Ok(())
}

#[tauri::command]
fn error_db(st: S) -> errors::ErrorDb {
    st.errors.lock().unwrap().clone()
}

// ---------- saves ----------

#[tauri::command]
fn backup_now(st: S, player_id: String) -> R<String> {
    e(assert_quiet(&st))?;
    let cfg = st.cfg.lock().unwrap().clone();
    let (zip, added) = e(post_run_saves(&st, &cfg, &player_id, None))?;
    Ok(tr!(
        "main.new_save_archived",
        a0 = zip
            .map(|z| tr!(
                "main.backup_zip",
                zip = z.file_name().unwrap().to_string_lossy()
            ))
            .unwrap_or(tr!("main.no_saves_folder_yet").to_string()),
        added = added,
    ))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ArchiveItem {
    entry: saves::Entry,
    group: String,
    order: u32,
    matched: bool,
    autosave: bool,
    in_slot: Option<String>,
    note: String,
    pinned: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ArchiveView {
    player: Player,
    items: Vec<ArchiveItem>,
    slots: Vec<saves::Slot>,
    backups: Vec<(String, u64, bool)>,
    chapters: Vec<String>,
    unmatched: Vec<String>,
    library_dir: String,
    backups_dir: String,
    saves_dir: String,
}

#[tauri::command]
fn archive_view(st: S, player_id: String) -> R<ArchiveView> {
    let pr = players_root(&st);
    let p = e(model::load_player(&pr, &player_id))?;
    let pp = PlayerPaths::new(&pr, &player_id);
    let ch = load_chapters(&st);
    let slots = e(saves::slots(&pp.saves()))?;
    let mut unmatched = vec![];
    let entries = saves::library_entries(&pp.library());
    let mission_of = |en: &saves::Entry| {
        en.info
            .mission
            .clone()
            .unwrap_or_else(|| en.info.title.clone().unwrap_or_default())
    };
    let mut places = ch
        .place_all(
            &entries
                .iter()
                .map(|en| (mission_of(en), en.info.percent))
                .collect::<Vec<_>>(),
        )
        .into_iter();
    let items = entries
        .into_iter()
        .map(|en| {
            let title = en.info.title.clone().unwrap_or_default();
            let mission = mission_of(&en);
            let pl = places.next().unwrap();
            if !pl.matched && !mission.is_empty() && !unmatched.contains(&mission) {
                unmatched.push(mission.clone());
            }
            ArchiveItem {
                autosave: en.info.autosave == Some(true) || ch.is_autosave(&title, &en.info.slot),
                in_slot: slots
                    .iter()
                    .find(|s| s.hash.eq_ignore_ascii_case(&en.info.hash))
                    .map(|s| s.name.clone()),
                note: p.notes.get(&en.id).cloned().unwrap_or_default(),
                pinned: p.pinned_saves.contains(&en.id),
                group: pl.group,
                order: pl.order,
                matched: pl.matched,
                entry: en,
            }
        })
        .collect();
    let backups = saves::list_backups(&pp.backups())
        .into_iter()
        .map(|(n, s)| {
            let pin = p.pinned_backups.contains(&n);
            (n, s, pin)
        })
        .collect();
    Ok(ArchiveView {
        chapters: ch.chapters.iter().map(|c| c.name.clone()).collect(),
        unmatched,
        items,
        slots,
        backups,
        library_dir: pp.library().display().to_string(),
        backups_dir: pp.backups().display().to_string(),
        saves_dir: pp.saves().display().to_string(),
        player: p,
    })
}

#[tauri::command]
fn assign_chapter(st: S, mission: String, chapter: String) -> R<()> {
    // A list that can't be read is an error here: saving over it would lose what it holds.
    let mut ch = e(Chapters::load(&chapters_path(&st)))?;
    ch.assign(&mission, &chapter);
    e(ch.save(&chapters_path(&st)))
}

#[tauri::command]
fn set_save_note(
    st: S,
    player_id: String,
    entry_id: String,
    note: Option<String>,
    pinned: Option<bool>,
) -> R<()> {
    let pr = players_root(&st);
    let mut p = e(model::load_player(&pr, &player_id))?;
    if let Some(n) = note {
        if n.trim().is_empty() {
            p.notes.remove(&entry_id);
        } else {
            p.notes.insert(entry_id.clone(), n);
        }
    }
    if let Some(pin) = pinned {
        p.pinned_saves.retain(|x| x != &entry_id);
        if pin {
            p.pinned_saves.push(entry_id);
        }
    }
    e(model::save_player(&pr, &p))
}

#[tauri::command]
fn pin_backup(st: S, player_id: String, name: String, pinned: bool) -> R<()> {
    let pr = players_root(&st);
    let mut p = e(model::load_player(&pr, &player_id))?;
    p.pinned_backups.retain(|x| x != &name);
    if pinned {
        p.pinned_backups.push(name);
    }
    e(model::save_player(&pr, &p))
}

fn check_lock(p: &Player, confirm_name: &Option<String>) -> Result<()> {
    if p.locked && confirm_name.as_deref().map(str::trim) != Some(p.name.as_str()) {
        bail!(tr!("main.is_locked_type_the_player_s", name = p.name));
    }
    Ok(())
}

/// Spec 8.2 / 9.3: archive and zip first, then put the save into its slot (or another one).
#[tauri::command]
fn restore_save(
    st: S,
    player_id: String,
    entry_id: String,
    to_slot: Option<u32>,
    confirm_name: Option<String>,
) -> R<String> {
    e(assert_quiet(&st))?;
    let cfg = st.cfg.lock().unwrap().clone();
    let pr = cfg.players_root(&st.root);
    let p = e(model::load_player(&pr, &player_id))?;
    e(check_lock(&p, &confirm_name))?;
    e(post_run_saves(&st, &cfg, &player_id, None))?;
    let _g = st.busy.lock().unwrap();
    let pp = PlayerPaths::new(&pr, &player_id);
    let entry = saves::library_entries(&pp.library())
        .into_iter()
        .find(|x| x.id == entry_id)
        .ok_or(tr!("main.no_such_library_save"))?;
    let r = e(saves::restore(&pp.saves(), &entry, to_slot))?;
    log(
        &st.root,
        &format!("restore {entry_id} into {r} for {player_id}"),
    );
    Ok(tr!("main.restored_into_a_backup_zip_was", r = r))
}

#[tauri::command]
fn restore_backup(
    st: S,
    player_id: String,
    name: String,
    confirm_name: Option<String>,
) -> R<String> {
    e(assert_quiet(&st))?;
    let cfg = st.cfg.lock().unwrap().clone();
    let pr = cfg.players_root(&st.root);
    let p = e(model::load_player(&pr, &player_id))?;
    e(check_lock(&p, &confirm_name))?;
    let pp = PlayerPaths::new(&pr, &player_id);
    let zip = pp.backups().join(&name);
    if !zip.is_file() {
        return Err(tr!("main.no_such_backup").to_string());
    }
    e(post_run_saves(&st, &cfg, &player_id, None))?;
    let _g = st.busy.lock().unwrap();
    let moved = if pp.saves().exists() {
        Some(e(util::move_to_delete(&st.root.root, &pp.saves()))?)
    } else {
        None
    };
    e(saves::extract_backup(&zip, &pp.saves()))?;
    Ok(tr!(
        "main.restored",
        name = name,
        a0 = moved
            .map(|m| tr!("main.previous_folder_is_in", path = m.display()))
            .unwrap_or_default()
    ))
}

#[tauri::command]
fn copy_save_to_player(st: S, from_player: String, entry_id: String, to_player: String) -> R<()> {
    let pr = players_root(&st);
    let src = PlayerPaths::new(&pr, &from_player)
        .library()
        .join(&entry_id);
    let dst = PlayerPaths::new(&pr, &to_player).library().join(&entry_id);
    if !src.is_dir() {
        return Err(tr!("main.no_such_library_save").to_string());
    }
    if dst.exists() {
        return Err(tr!("main.that_player_already_has_this_save").to_string());
    }
    e(util::copy_tree(&src, &dst).map(|_| ()))
}

// ---------- import ----------

/// Copy (never move) a `...\7952987A\saves` folder into a player's data folder; the current one is zipped and archived first.
#[tauri::command]
fn import_saves(st: S, player_id: String, source: String) -> R<String> {
    e(assert_quiet(&st))?;
    let cfg = st.cfg.lock().unwrap().clone();
    let pr = cfg.players_root(&st.root);
    let pp = PlayerPaths::new(&pr, &player_id);
    let src = e(find_saves_folder(Path::new(source.trim())))?;
    e(post_run_saves(&st, &cfg, &player_id, None))?;
    let _g = st.busy.lock().unwrap();
    if pp.saves().exists()
        && std::fs::read_dir(pp.saves())
            .map(|mut r| r.next().is_some())
            .unwrap_or(false)
    {
        e(util::move_to_delete(&st.root.root, &pp.saves()))?;
    }
    let n = e(util::copy_tree(&src, &pp.saves()))?;
    let added = e(saves::archive(&pp.saves(), &pp.library(), Some("import")))?;
    Ok(tr!(
        "main.copied_files_saves_archived",
        n = n,
        len = added.len()
    ))
}

/// The saves folder for an import: the folder itself, or `saves` under a `7952987A`, data,
/// portable or layer folder picked instead.
fn find_saves_folder(picked: &Path) -> Result<PathBuf> {
    let src =
        std::fs::canonicalize(picked).map_err(|x| anyhow::anyhow!("{}: {x}", picked.display()))?;
    let t = store::TITLE_ID;
    for cand in [
        src.clone(),
        src.join("saves"),
        src.join(t).join("saves"),
        src.join("data").join(t).join("saves"),
        src.join("portable").join("data").join(t).join("saves"),
    ] {
        if saves::slots(&cand).map(|s| !s.is_empty()).unwrap_or(false) {
            return Ok(cand);
        }
    }
    bail!(tr!(
        "main.no_saves_found_in_pick_the",
        a0 = picked.display(),
        t = t
    ))
}

#[tauri::command]
fn import_library(st: S, player_id: String, source: String) -> R<String> {
    let _g = st.busy.lock().unwrap();
    let pp = PlayerPaths::new(&players_root(&st), &player_id);
    let n = e(saves::import_library(Path::new(&source), &pp.library()))?;
    Ok(tr!("main.library_saves_imported", n = n))
}

#[tauri::command]
fn default_saves_folder() -> String {
    std::env::var("LOCALAPPDATA")
        .map(|l| format!("{l}\\larp\\data\\7952987A\\saves"))
        .unwrap_or_default()
}

#[tauri::command]
fn open_path(st: S, path: String) -> R<()> {
    // Explorer opens Documents for anything it can't read: a relative path (`.\cache`), forward
    // slashes, a folder that doesn't exist yet, or `/select,` quoted as one argument.
    let mut p = st.root.resolve(&path.trim().replace('/', "\\"));
    while !p.exists() {
        match p.parent() {
            Some(up) if !up.as_os_str().is_empty() => p = up.to_path_buf(),
            _ => return Err(tr!("main.folder_not_found", path = path)),
        }
    }
    let mut cmd = std::process::Command::new("explorer");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if p.is_file() {
            cmd.raw_arg(format!("/select,\"{}\"", p.display()));
        } else {
            cmd.raw_arg(format!("\"{}\"", p.display()));
        }
    }
    #[cfg(not(windows))]
    cmd.arg(&p);
    cmd.spawn().map(|_| ()).map_err(|x| x.to_string())
}

// ---------- PC checks, install files, mods ----------

#[tauri::command]
fn pc_check_list() -> Vec<setup::CheckInfo> {
    setup::checks()
}

/// The install the tools work on: the one named, else the current player's, else the default.
fn tool_install(st: &AppState, install_id: Option<String>) -> Option<store::Install> {
    let cfg = st.cfg.lock().unwrap().clone();
    let id = install_id.filter(|s| !s.is_empty()).or_else(|| {
        model::load_player(&cfg.players_root(&st.root), &cfg.current_player)
            .ok()
            .map(|p| p.install)
            .filter(|s| !s.is_empty())
    });
    id.and_then(|i| cfg.install(&i).cloned())
        .or_else(|| cfg.install(&cfg.default_install).cloned())
}

fn with_setup<T>(st: &AppState, install_id: Option<String>, f: impl FnOnce(&setup::Ctx) -> T) -> T {
    let cfg = st.cfg.lock().unwrap().clone();
    let mut inst = tool_install(st, install_id);
    let kind = inst
        .as_ref()
        .and_then(|i| st.kinds.lock().unwrap().kinds.get(&i.kind).cloned());
    if let (Some(i), Some(k)) = (&mut inst, &kind) {
        libraries::effective(&st.root, &cfg, k, i);
    }
    let ctx = setup::Ctx {
        root: &st.root,
        install: inst.as_ref(),
        kind: kind.as_ref(),
        game_dir: if cfg.game_dir.trim().is_empty() {
            PathBuf::new()
        } else {
            st.root.resolve(&cfg.game_dir)
        },
        game_exe_name: cfg.game_exe_name.clone(),
    };
    f(&ctx)
}

/// Run PC checks: the ids given, all when empty, or with `before_play` the ones turned on for
/// before Play. Off the UI thread (reading Windows' settings takes a second).
#[tauri::command]
async fn pc_checks(
    st: State<'_, Arc<AppState>>,
    ids: Vec<String>,
    install_id: Option<String>,
    before_play: Option<bool>,
) -> R<Vec<setup::Check>> {
    let st = st.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let ids = if before_play == Some(true) {
            let cfg = st.cfg.lock().unwrap().clone();
            let on: Vec<String> = setup::checks()
                .into_iter()
                .filter(|c| setup::before_play(&cfg.checks_before_play, c.id))
                .map(|c| c.id.to_string())
                .collect();
            if on.is_empty() {
                return Ok(vec![]);
            }
            on
        } else {
            ids
        };
        Ok(with_setup(&st, install_id, |ctx| setup::run(&ids, ctx)))
    })
    .await
    .map_err(|x| x.to_string())?
}

#[tauri::command]
async fn pc_fix(st: State<'_, Arc<AppState>>, id: String, install_id: Option<String>) -> R<String> {
    let st = st.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let r = with_setup(&st, install_id, |ctx| setup::apply(&id, ctx));
        match &r {
            Ok(m) => log(&st.root, &format!("PC check fix {id}: {m}")),
            Err(x) => log(&st.root, &format!("PC check fix {id} FAILED: {x:#}")),
        }
        e(r)
    })
    .await
    .map_err(|x| x.to_string())?
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct InstallFiles {
    install_name: String,
    files: Vec<setup::FileResult>,
    game: setup::Check,
    shaders: Option<setup::Check>,
    scripts_dir: String,
    /// The layer's own DLSS 5 folder, when its form sets one.
    dlss5_dir: Option<String>,
}

#[cfg(test)]
mod default_data_tests {
    use super::*;

    #[test]
    fn a_layers_default_data_is_its_own_data_folder_else_local_app_data() {
        let t = tempfile::tempdir().unwrap();
        let exe = t.path().join("vodka").join("vodka.exe");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        let lad = Some(t.path().join("lad"));
        let larp: Vec<String> = vec!["larp".into(), "data".into()];
        let darner = kinds::Kind {
            default_data: r"darner\data".into(),
            ..Default::default()
        };
        assert_eq!(
            layer_default_data(
                &t.path().join("d").join("darner.exe"),
                lad.clone(),
                &darner.default_data_parts()
            ),
            Some(t.path().join("lad").join("darner").join("data"))
        );
        assert_eq!(
            layer_default_data(&exe, lad.clone(), &larp),
            Some(t.path().join("lad").join("larp").join("data"))
        );
        std::fs::create_dir_all(exe.parent().unwrap().join("data")).unwrap();
        assert_eq!(
            layer_default_data(&exe, lad.clone(), &larp),
            Some(exe.parent().unwrap().join("data"))
        );
        assert_eq!(
            layer_default_data(&t.path().join("x").join("larp.exe"), None, &larp),
            None
        );
        // VODKA shares larp's folder, so its settings.ini there is larp's: none is suggested.
        let k = kinds::Kinds::built_in();
        assert!(own_default_data(&k, "vodka").is_empty());
        assert_eq!(own_default_data(&k, "larp"), larp);
        assert_eq!(own_default_data(&k, "darner"), ["darner", "data"]);
        // MiniXS and Victory, too.
        assert_eq!(own_default_data(&k, "victory"), ["victory", "data"]);
        assert!(own_default_data(&k, "minixs").is_empty());
        let other = t.path().join("v2").join("vodka.exe");
        assert_eq!(layer_default_data(&other, lad.clone(), &[]), None);
    }
}

/// The `scripts` folder shipped beside the launcher (the repository's in development).
fn scripts_dir(st: &AppState) -> PathBuf {
    scripts::dir(&st.root.exe_dir)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ScriptsView {
    dir: String,
    scripts: Vec<scripts::Script>,
}

/// The download scripts in the scripts folder, read now.
#[tauri::command]
fn list_scripts(st: State<'_, Arc<AppState>>) -> ScriptsView {
    let dir = scripts_dir(&st);
    ScriptsView {
        scripts: scripts::list(&dir),
        dir: dir.display().to_string(),
    }
}

/// What running a script will do, to show before it runs.
#[tauri::command]
fn script_plan(st: State<'_, Arc<AppState>>, file: String, args: Vec<String>) -> R<scripts::Plan> {
    e(scripts::plan(&scripts_dir(&st), &file, &args))
}

/// Runs a script in its own console window. Sends `script-ended` when its window closes.
#[tauri::command]
fn run_script(
    app: tauri::AppHandle,
    st: State<'_, Arc<AppState>>,
    file: String,
    args: Vec<String>,
) -> R<String> {
    let st = st.inner().clone();
    let r = (|| {
        let p = scripts::plan(&scripts_dir(&st), &file, &args)?;
        log(&st.root, &format!("Running {}", p.command));
        let (root, name) = (st.root.clone(), p.file.clone());
        let pid = scripts::run(&p, move |code| {
            log(&root, &format!("{name} ended, exit code {code:?}"));
            let _ = tauri::Emitter::emit(
                &app,
                "script-ended",
                serde_json::json!({ "file": name, "code": code }),
            );
        })?;
        Ok(tr!("main.script_started", file = p.file, pid = pid))
    })();
    if let Err(x) = &r {
        log(&st.root, &format!("Running {file} FAILED: {x:#}"));
    }
    e(r)
}

#[tauri::command]
async fn install_files(
    st: State<'_, Arc<AppState>>,
    install_id: Option<String>,
) -> R<InstallFiles> {
    let st = st.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        with_setup(&st, install_id, |ctx| {
            let inst = ctx.install.ok_or(tr!("main.add_an_install_first"))?;
            let mut files = setup::check_files(inst, ctx.root, &setup::runtimes(), ctx.kind);
            let shared = libraries::dir(&st.root, &st.cfg.lock().unwrap()).display().to_string();
            for f in files.iter_mut().filter(|f| libraries::is_shared(inst, &f.library)) {
                f.shared_from = shared.clone();
            }
            Ok(InstallFiles {
                install_name: inst.name.clone(),
                files,
                game: setup::check_game_files(&ctx.game_dir, &ctx.game_exe_name),
                shaders: Some(setup::check_shader_replace(
                    inst,
                    ctx.root,
                    ctx.kind.is_some_and(|k| k.needs_shader_replace(true)),
                )),
                scripts_dir: scripts_dir(&st).display().to_string(),
                dlss5_dir: dlss5::own_folder(&ctx.root.resolve(&inst.exe))
                    .map(|d| d.display().to_string()),
            })
        })
    })
    .await
    .map_err(|x| x.to_string())?
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ModsView {
    /// The layer loads native mods at all.
    supported: bool,
    /// A player can have their own folder (the layer takes a mods folder variable).
    player_folders: bool,
    install_name: String,
    install_dir: String,
    install_files: Vec<mods::ModFile>,
    player_dir: String,
    player_files: Vec<mods::ModFile>,
    /// The player's choice: "" the install's, "player", "off".
    mode: String,
    /// Other folders the layer loads mods from by itself, shown for reference.
    also_loaded: Vec<String>,
    /// Things that change what loads (VISE beside the exe, LARP_NO_MODS in the install).
    notes: Vec<String>,
    /// VISE beside the exe: "on", "off", or "" when it isn't installed.
    vise: String,
}

fn mods_dirs(
    st: &AppState,
    player_id: &str,
    install_id: Option<String>,
) -> Result<(
    PathBuf,
    PathBuf,
    store::Install,
    Option<kinds::ModsSupport>,
    Player,
)> {
    let (player, inst, kind) = launch_parts(st, Some(player_id.to_string()), install_id)?;
    let pr = players_root(st);
    let pp = model::PlayerPaths::new(&pr, &player.id);
    Ok((
        mods::install_dir(&st.root.resolve(&inst.exe)),
        pp.mods(),
        inst,
        kind.mods,
        player,
    ))
}

#[tauri::command]
fn mods_view(st: S, player_id: String, install_id: Option<String>) -> R<ModsView> {
    let (idir, pdir, inst, support, player) = e(mods_dirs(&st, &player_id, install_id))?;
    let exe = st.root.resolve(&inst.exe);
    let mut notes = vec![];
    let (_, _, kind) = e(launch_parts(
        &st,
        Some(player_id.clone()),
        Some(inst.id.clone()),
    ))?;
    if let Some(var) = run::mods_off_in_extra_env(&inst, &kind) {
        notes.push(tr!(
            "main.s_extra_environment_sets_1_so",
            name = inst.name,
            var = var
        ));
    }
    let vise = mods::vise_state(&exe);
    if !vise.is_empty() {
        notes.push(tr!("main.vise_is_installed_beside_the_exe").to_string());
    }
    let mut also_loaded = vec![];
    if inst.kind == "larp" {
        if let Some(r) = util::under_larp_root(&exe) {
            let d = r.join("mods");
            if d != idir {
                also_loaded.push(d.display().to_string());
            }
        }
        if let Ok(l) = std::env::var("LOCALAPPDATA") {
            also_loaded.push(format!("{l}\\larp\\mods"));
        }
    }
    Ok(ModsView {
        also_loaded,
        notes,
        vise,
        supported: support.is_some(),
        player_folders: support.as_ref().is_some_and(|m| m.dir_env.is_some()),
        install_name: inst.name,
        install_files: mods::list(&idir),
        install_dir: idir.display().to_string(),
        player_files: mods::list(&pdir),
        player_dir: pdir.display().to_string(),
        mode: player.mods,
    })
}

fn mods_target(
    st: &AppState,
    scope: &str,
    player_id: &str,
    install_id: Option<String>,
) -> Result<PathBuf> {
    assert_quiet(st)?;
    let (idir, pdir, ..) = mods_dirs(st, player_id, install_id)?;
    match scope {
        "install" => Ok(idir),
        "player" => Ok(pdir),
        _ => bail!(tr!("main.unknown_mods_folder", scope = scope)),
    }
}

#[tauri::command]
fn mods_set_vise(st: S, player_id: String, install_id: Option<String>, on: bool) -> R<()> {
    e(assert_quiet(&st))?;
    let (_, _, inst, ..) = e(mods_dirs(&st, &player_id, install_id))?;
    e(mods::set_vise(&st.root.resolve(&inst.exe), on))
}

#[tauri::command]
fn mods_set_enabled(
    st: S,
    scope: String,
    player_id: String,
    install_id: Option<String>,
    name: String,
    on: bool,
) -> R<()> {
    let dir = e(mods_target(&st, &scope, &player_id, install_id))?;
    e(mods::set_enabled(&dir, &name, on))
}

#[tauri::command]
fn mods_add(
    st: S,
    scope: String,
    player_id: String,
    install_id: Option<String>,
    files: Vec<String>,
) -> R<Vec<String>> {
    let dir = e(mods_target(&st, &scope, &player_id, install_id))?;
    let files: Vec<PathBuf> = files.into_iter().map(PathBuf::from).collect();
    e(mods::add(&dir, &files, &st.root.root.join("_to_delete")))
}

#[tauri::command]
fn mods_remove(
    st: S,
    scope: String,
    player_id: String,
    install_id: Option<String>,
    name: String,
) -> R<String> {
    let dir = e(mods_target(&st, &scope, &player_id, install_id))?;
    e(mods::remove(&dir, &name, &st.root.root.join("_to_delete"))).map(|p| p.display().to_string())
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Dlss5View {
    /// The layer loads mods (ReShade comes in that way).
    supported: bool,
    install_name: String,
    exe_dir: String,
    /// The folder normal DLSS comes from (copied into dlss5\ when it has none).
    dlss_dir: String,
    status: dlss5::Status,
    /// DLSS 5 for this player: "on", "off" or "" (not chosen: off).
    on_for_player: String,
    install_choice: String,
    gpu_tier: String,
    /// The layer's own DLSS 5 folder, when its form sets one.
    own_dir: Option<String>,
}

fn dlss5_parts(
    st: &AppState,
    player_id: &str,
) -> Result<(Player, store::Install, kinds::Kind, PathBuf)> {
    let (player, inst, kind) = launch_parts(st, Some(player_id.to_string()), None)?;
    let exe = st.root.resolve(&inst.exe);
    Ok((player, inst, kind, exe))
}

#[tauri::command]
async fn dlss5_view(st: S<'_>, player_id: String) -> R<Dlss5View> {
    let (player, inst, kind, exe) = e(dlss5_parts(&st, &player_id))?;
    let exe_dir = exe.parent().unwrap_or(Path::new(".")).to_path_buf();
    let dlss_dir = if let Some(d) = inst.shared.get("dlss") {
        d.clone()
    } else if inst.dlss_path.trim().is_empty() {
        exe_dir.join("dlss")
    } else {
        st.root.resolve(&inst.dlss_path)
    };
    let gpu = tauri::async_runtime::spawn_blocking(|| setup::main_gpu_name())
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    Ok(Dlss5View {
        supported: kind.mods.is_some(),
        install_name: inst.name.clone(),
        exe_dir: exe_dir.display().to_string(),
        dlss_dir: dlss_dir.display().to_string(),
        status: dlss5::status(&exe),
        on_for_player: if run::dlss5_pick(&inst, &player).is_some() {
            "on".into()
        } else {
            "off".into()
        },
        install_choice: inst.options.get("dlss5").cloned().unwrap_or_default(),
        gpu_tier: dlss5::gpu_tier(&gpu).unwrap_or("").to_string(),
        own_dir: dlss5::own_folder(&exe).map(|d| d.display().to_string()),
    })
}

#[tauri::command]
fn dlss5_add_files(st: S, player_id: String, files: Vec<String>) -> R<String> {
    e(assert_quiet(&st))?;
    let (.., exe) = e(dlss5_parts(&st, &player_id))?;
    let files: Vec<PathBuf> = files.into_iter().map(PathBuf::from).collect();
    let done = e(dlss5::add_files(
        &exe,
        &files,
        &st.root.root.join("_to_delete"),
    ))?;
    log(
        &st.root,
        &format!("DLSS 5 files added: {}", done.join(", ")),
    );
    Ok(tr!(
        "main.file_put_in",
        len = done.len(),
        a2 = dlss5::folder(&exe).display()
    ))
}

#[tauri::command]
fn dlss5_copy_dlss(st: S, player_id: String) -> R<String> {
    e(assert_quiet(&st))?;
    let (_, inst, _, exe) = e(dlss5_parts(&st, &player_id))?;
    let from = if let Some(d) = inst.shared.get("dlss") {
        d.clone()
    } else if inst.dlss_path.trim().is_empty() {
        exe.parent().unwrap_or(Path::new(".")).join("dlss")
    } else {
        st.root.resolve(&inst.dlss_path)
    };
    let done = e(dlss5::copy_dlss(&exe, &from))?;
    Ok(if done.is_empty() {
        tr!("main.nothing_to_copy_has_no_dlss", a0 = from.display())
    } else {
        tr!(
            "main.copied_from",
            done = done.join(", "),
            a1 = from.display()
        )
    })
}

#[tauri::command]
fn dlss5_remove(st: S, player_id: String) -> R<String> {
    e(assert_quiet(&st))?;
    let (.., exe) = e(dlss5_parts(&st, &player_id))?;
    let moved = e(dlss5::remove(&exe, &st.root.root.join("_to_delete")))?;
    Ok(tr!(
        "main.the_dlss_5_folder_was_moved",
        a0 = moved.display()
    ))
}

#[tauri::command]
fn mods_add_reshade(
    st: S,
    scope: String,
    player_id: String,
    install_id: Option<String>,
    dll: String,
    addons: Vec<String>,
) -> R<Vec<String>> {
    let dir = e(mods_target(&st, &scope, &player_id, install_id))?;
    let addons: Vec<PathBuf> = addons.into_iter().map(PathBuf::from).collect();
    e(mods::add_reshade(
        &dir,
        Path::new(&dll),
        &addons,
        &st.root.root.join("_to_delete"),
    ))
}

/// Checks, in the background, what each layer's exe takes (once per exe), then tells the
/// interface to read the state again.
fn probe_layers(app: tauri::AppHandle, st: Arc<AppState>) {
    std::thread::spawn(move || {
        let installs = st.cfg.lock().unwrap().installs.clone();
        let kinds = st.kinds.lock().unwrap().clone();
        let mut any = false;
        for i in installs {
            let Some(k) = kinds.kinds.get(&i.kind) else {
                continue;
            };
            let exe = st.root.resolve(&i.exe);
            let now = caps::caps(&st.root, &i, Some(k));
            if caps::asks(k) && exe.is_file() && now.console_flag.is_none() && now.preload.is_none() {
                caps::probe(&st.root, &exe, k);
                any = true;
            }
        }
        if any {
            use tauri::Emitter;
            let _ = app.emit("layer-caps", ());
        }
    });
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GpuSummary {
    name: String,
    vendor: String,
    vram_gib: f64,
}

/// The main graphics card (read once per launcher run, about a second the first time).
#[tauri::command]
async fn gpu_summary() -> Option<GpuSummary> {
    tauri::async_runtime::spawn_blocking(|| {
        setup::main_gpu().map(|(g, v)| GpuSummary {
            name: g.name,
            vendor: v.to_string(),
            vram_gib: g.vram_bytes / (1u64 << 30) as f64,
        })
    })
    .await
    .ok()
    .flatten()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VramLastRun {
    peak_used_mb: u64,
    median_used_mb: u64,
    median_budget_mb: u64,
    pressure: bool,
    gpu: String,
}

/// VODKA's `vram-observed.json` beside the player's settings.ini, when it was written with
/// this PC's card and the settings the next run would use (read only; unknown fields ignored).
#[tauri::command]
async fn vram_last_run(st: State<'_, Arc<AppState>>, player_id: String) -> R<Option<VramLastRun>> {
    let st = st.inner().clone();
    tauri::async_runtime::spawn_blocking(move || -> R<Option<VramLastRun>> {
        let (player, install, _) = e(launch_parts(&st, Some(player_id), None))?;
        let cfg = st.cfg.lock().unwrap().clone();
        let pp = PlayerPaths::new(&cfg.players_root(&st.root), &player.id);
        let path = pp.title().join("vram-observed.json");
        let Ok(v) = util::read_json::<serde_json::Value>(&path) else {
            return Ok(None);
        };
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        let n = |k: &str| v.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
        let gpu = s("gpu");
        if setup::main_gpu_name().is_none_or(|g| g.trim() != gpu.trim()) {
            return Ok(None);
        }
        let console = console_value(&player, &install);
        if !console.is_empty() && !s("console").is_empty() && s("console") != console {
            return Ok(None);
        }
        let values = settings::run_values(&st.root, &cfg, &player);
        let same = [
            ("upscaler", "upscaler"),
            ("upscalerMode", "upscaler_mode"),
            ("scalingMode", "scaling_mode"),
            ("rayReconstruction", "ray_reconstruction"),
            ("frameGeneration", "frame_generation"),
            ("frameGenerator", "frame_generator"),
            ("textureDetail", "texture_detail"),
            ("frameWarp", "frame_warp"),
            ("neuralRendering", "neural_rendering"),
            ("neuralRenderingScale", "neural_rendering_scale"),
            ("bvhQuality", "bvh_quality"),
            ("vehicleMaxTextureQuality", "vehicle_max_texture_quality"),
        ]
        .iter()
        .all(|(field, key)| {
            v.get(*field).and_then(|x| x.as_str()).is_none_or(|f| {
                f == values.get(*key).map(String::as_str).unwrap_or("default")
            })
        });
        if !same {
            return Ok(None);
        }
        Ok(Some(VramLastRun {
            peak_used_mb: n("peakUsedMb"),
            median_used_mb: n("medianUsedMb"),
            median_budget_mb: n("medianBudgetMb"),
            pressure: n("maxPressureLevel") > 0 || n("overTargetSamples") > 0,
            gpu,
        }))
    })
    .await
    .map_err(|x| x.to_string())?
}

fn main() {
    let root = Root::detect().expect("launcher folder");
    root.ensure_defaults().expect("default files");
    let cfg = Config::load(&root).unwrap_or_else(|x| {
        log(
            &root,
            &format!("config.json unreadable ({x:#}); starting empty, the file is kept"),
        );
        Config::default()
    });
    let kinds = typefiles::load(&root);
    let errs: errors::ErrorDb =
        serde_json::from_str(include_str!("../defaults/errors.json")).unwrap();
    log(
        &root,
        &format!(
            "start; root {} (portable {})",
            root.root.display(),
            root.portable
        ),
    );
    let mut cfg = cfg;
    if ensure_machine(&mut cfg) {
        let _ = cfg.save(&root);
    }
    let state = Arc::new(AppState {
        root,
        cfg: Mutex::new(cfg),
        kinds: Mutex::new(kinds),
        errors: Mutex::new(errs),
        run: Mutex::new(None),
        job: Mutex::new(None),
        live_log: std::sync::atomic::AtomicBool::new(true),
        busy: Mutex::new(()),
    });
    recover_sync(state.clone());
    let probe_state = state.clone();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            probe_layers(app.handle().clone(), probe_state);
            Ok(())
        })
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            prepare_status,
            prepare_start,
            list_scripts,
            update_inspect,
            update_apply,
            dxcache_view,
            dxcache_clear,
            default_settings_ini,
            script_plan,
            run_script,
            get_state,
            set_live_log,
            save_paths,
            save_install,
            remove_install,
            set_default_install,
            find_installs,
            layer_zip_inspect,
            layer_zip_unpack,
            typefiles::reload_layer_types,
            typefiles::seen_layer_types,
            create_player,
            update_player,
            select_player,
            delete_player,
            save_profile,
            delete_profile,
            import_profile,
            profile_presets,
            profile_from_preset,
            find_settings_files,
            reshade_create,
            reshade_from_dlss5,
            reshade_duplicate,
            reshade_rename,
            reshade_remove,
            reshade_add,
            reshade_set_preset,
            reshade_set_fast_start,
            reshade_set_addon,
            reshade_export,
            reshade_folder,
            get_schema,
            set_schema_source,
            resolve_setting,
            play,
            tool,
            stop,
            error_db,
            backup_now,
            archive_view,
            assign_chapter,
            set_save_note,
            pin_backup,
            restore_save,
            restore_backup,
            copy_save_to_player,
            import_saves,
            import_library,
            default_saves_folder,
            open_path,
            pc_check_list,
            save_launcher_options,
            pc_checks,
            pc_fix,
            install_files,
            mods_view,
            mods_set_enabled,
            mods_set_vise,
            mods_add,
            mods_remove,
            mods_add_reshade,
            dlss5_view,
            dlss5_add_files,
            dlss5_copy_dlss,
            dlss5_remove,
            set_sync,
            sync_prepare,
            sync_now,
            sync_resolve,
            sync_force_unlock,
            sync_share,
            sync_remote_players,
            sync_join,
            sync_stop,
            sync_history,
            gpu_summary,
            vram_last_run,
            save_global_env,
            layer_page,
            reference_set_aside,
            discover_options,
            pipeline_library,
            pipeline_seed,
            pipeline_collect_all,
            portable_plan,
            portable_make,
            find_component_files,
            import_component_file,
            replace_file_copies,
            perf_details,
            perf_sessions,
            libraries::libraries_view,
            libraries::libraries_layer,
            libraries::libraries_find,
            libraries::libraries_add,
            libraries::libraries_repair,
            libraries::libraries_remove_unused,
            libraries::libraries_set_dir,
            libraries::libraries_use,
            libraries::libraries_replace,
            freeup::freeup_view,
            freeup::freeup_move,
            preview::start_preview,
            trash::trash_view,
            trash::trash_empty
        ])
        .run(tauri::generate_context!())
        .expect("error while running the launcher");
}
