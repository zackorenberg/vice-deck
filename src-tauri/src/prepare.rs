//! Prepare: one job that gets a layer ready to play (its settings list, known pipelines,
//! translated shaders, built pipelines), run here and not in the window, and a record of what it
//! was made for, so a later start can say "ready" or what changed since.
//!
//! The layer's own steps are the tools of `run::tool_start`; which ones make up Quick and Full is
//! in its type file (`prepare`). A step is judged by what the layer said, not only its exit code.
use crate::kinds::Kind;
use crate::model::{Player, PlayerPaths};
use crate::run::{Launch, Mode, Parts, RunEnded, assemble, tool_start};
use crate::store::{Install, Root};
use crate::util::{now_iso, read_json, slugify, write_json};
use crate::{AppState, caps, setup};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use tauri::Emitter;

/// What a type file says about preparing.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PrepareInfo {
    /// The layer's steps for each choice, as tool names (`translate:balanced`, `preload`).
    pub quick: Vec<String>,
    pub full: Vec<String>,
    /// Settings the shaders are translated for: changing one means preparing again.
    pub settings: Vec<String>,
    /// Variables that don't change what is prepared (`NAME`, or `NAME*` for a start).
    pub ignore_env: Vec<String>,
    /// Output that means a step finished but left something out.
    pub warnings: Vec<String>,
    /// The file in the cache folder where games list their pipelines, for a layer that can only
    /// make those: before the first game a preparation makes none.
    pub recorded: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StepState {
    Waiting,
    Running,
    Done,
    /// Finished, with something left out.
    Warned,
    /// It ran, and had nothing to work on.
    Nothing,
    Failed,
    Stopped,
}

impl StepState {
    fn finished(self) -> bool {
        matches!(self, StepState::Done | StepState::Warned)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub id: String,
    pub state: StepState,
    pub note: String,
}

/// The running job, as the window shows it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub player_id: String,
    pub install_id: String,
    pub install_name: String,
    /// `quick`, `full`, or a preload mode's id.
    pub choice: String,
    pub steps: Vec<Step>,
    pub stopping: bool,
    /// Set once it ended: every step finished.
    pub ok: Option<bool>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Record {
    pub version: u32,
    pub choice: String,
    pub date: String,
    pub complete: bool,
    pub steps: Vec<Step>,
    /// What the layer was prepared for: name → value.
    pub facts: BTreeMap<String, String>,
}

/// Finished preparations, kept in the cache folder they filled, so that another copy of Vice Deck
/// (or another player) using that folder knows of them.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct InCache {
    version: u32,
    records: Vec<Record>,
}

const IN_CACHE: &str = "vice-deck-prepared.json";
const KEPT_IN_CACHE: usize = 20;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// `none`, `ready`, `stale` or `partly`.
    pub state: &'static str,
    pub choice: String,
    pub date: String,
    /// For `stale`: what changed, in words.
    pub changed: Vec<String>,
    /// Quick and Full differ for this layer.
    pub two: bool,
    /// The layer has no preparation of its own: it makes everything while playing.
    pub nothing: bool,
    /// No list of pipelines from an earlier game, which Quick goes by.
    pub no_drawn: bool,
    /// Nothing is on record, but the cache folder already holds files.
    pub filled: bool,
    /// Steps that finished with something left out, or did not finish.
    pub notes: Vec<String>,
}

// ---------- what a choice does ----------

/// Quick and Full, from the type file; else the recommended preload for both.
fn info(kind: &Kind) -> PrepareInfo {
    let mut p = kind.prepare.clone().unwrap_or_default();
    if p.quick.is_empty() {
        let modes = &kind.preload_modes;
        p.quick = match modes.iter().find(|m| m.recommended).or(modes.first()) {
            Some(m) => m.steps.clone(),
            None if kind.preload.is_some() => vec!["preload".into()],
            None => vec![],
        };
    }
    if p.full.is_empty() {
        p.full = p.quick.clone();
    }
    p
}

/// The layer's own steps for a choice.
fn layer_steps(kind: &Kind, choice: &str) -> Result<Vec<String>> {
    let p = info(kind);
    let steps = match choice {
        "quick" => p.quick,
        "full" => p.full,
        id => kind
            .preload_modes
            .iter()
            .find(|m| id.strip_prefix("mode:") == Some(m.id.as_str()))
            .map(|m| m.steps.clone())
            .unwrap_or_default(),
    };
    if steps.is_empty() {
        bail!(tr!("prepare.nothing_for_layer", name = kind.label));
    }
    Ok(steps)
}

/// All the steps, in order. `needs_list`: the layer has written no settings list yet.
fn plan(kind: &Kind, choice: &str, needs_list: bool) -> Result<Vec<Step>> {
    let mut ids = vec!["check".to_string()];
    // `file` counts too: the file wasn't there, so the layer has to write the list itself.
    if needs_list && kind.settings_list.as_ref().is_some_and(|s| matches!(s.how.as_str(), "short-start" | "file")) {
        ids.push("reference".into());
    }
    if kind.pipeline_library {
        ids.push("seed".into());
    }
    ids.extend(layer_steps(kind, choice)?);
    Ok(ids
        .into_iter()
        .map(|id| Step { id, state: StepState::Waiting, note: String::new() })
        .collect())
}

// ---------- judging a step ----------

/// What a layer's step came to, from what it printed. `text`: its whole log.
fn judge(kind: &Kind, ended: &RunEnded, text: &str, has_list: bool) -> (StepState, String) {
    let failed = || {
        let why = ended.errors.first().map(|e| e.title.clone());
        let code = ended.code.map_or("?".into(), |c| c.to_string());
        (StepState::Failed, why.unwrap_or_else(|| tr!("prepare.ended_with_code", code = code)))
    };
    let warning = info(kind).warnings.iter().find_map(|w| {
        let re = regex::Regex::new(w).ok()?;
        text.lines().rev().find(|l| re.is_match(l)).map(|l| l.trim().to_string())
    });
    let s = &ended.shaders;
    match ended.mode {
        Mode::Reference if has_list => (StepState::Done, String::new()),
        Mode::Reference => (StepState::Failed, tr!("prepare.no_settings_list").to_string()),
        Mode::Translate => {
            if ended.code != Some(0) {
                return failed();
            }
            match (s.done, s.total) {
                (_, Some(0)) => (StepState::Nothing, tr!("prepare.no_shaders_found").to_string()),
                (Some(d), Some(t)) if d < t => (StepState::Warned, tr!("prepare.shaders_left_out", done = d, total = t)),
                (_, None) => (StepState::Warned, tr!("prepare.no_counts").to_string()),
                _ => match warning {
                    Some(w) => (StepState::Warned, w),
                    None => (StepState::Done, ended.shader_summary.clone().unwrap_or_default()),
                },
            }
        }
        _ => {
            let says_so = kind.preload.as_ref().is_some_and(|p| !p.done_line.is_empty() || !p.done_regex.is_empty());
            // A game closed by force after its finish line has finished, whatever its exit code.
            if ended.finished || (ended.code == Some(0) && !says_so) {
                match warning {
                    Some(w) => (StepState::Warned, w),
                    None => (StepState::Done, String::new()),
                }
            } else if ended.code == Some(0) {
                (StepState::Failed, tr!("prepare.ended_without_finishing").to_string())
            } else {
                failed()
            }
        }
    }
}

// ---------- the record ----------

fn record_path(root: &Root, player: &str, install: &str, console: &str) -> PathBuf {
    let console = if console.is_empty() { "own" } else { console };
    root.root
        .join("prepared")
        .join(format!("{}--{}--{console}.json", slugify(install), slugify(player)))
}

/// A file's SHA-256, read again only when its size or time changed.
fn sha_of(path: &Path) -> String {
    type Known = BTreeMap<PathBuf, (u64, Option<std::time::SystemTime>, String)>;
    static KNOWN: OnceLock<Mutex<Known>> = OnceLock::new();
    let Ok(m) = std::fs::metadata(path) else { return String::new() };
    let (len, time) = (m.len(), m.modified().ok());
    let known = KNOWN.get_or_init(Default::default);
    if let Some((l, t, sha)) = known.lock().unwrap().get(path) {
        if *l == len && *t == time {
            return sha.clone();
        }
    }
    let sha = crate::util::sha256_file(path).unwrap_or_default();
    known.lock().unwrap().insert(path.into(), (len, time, sha.clone()));
    sha
}

/// The files under `dir` by name, size and time: enough to notice a replacement was changed.
fn listing(dir: &Path) -> String {
    let mut all: Vec<String> = walkdir(dir, 0)
        .into_iter()
        .filter_map(|p| {
            let m = std::fs::metadata(&p).ok()?;
            let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
            Some(format!("{}|{}|{t}", p.strip_prefix(dir).ok()?.display(), m.len()))
        })
        .collect();
    all.sort();
    if all.is_empty() {
        return String::new();
    }
    use sha2::Digest;
    crate::util::hex(&sha2::Sha256::digest(all.join("\n").as_bytes()))
}

fn walkdir(dir: &Path, depth: usize) -> Vec<PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        match e.file_type() {
            Ok(t) if t.is_dir() && depth < 4 => out.extend(walkdir(&e.path(), depth + 1)),
            Ok(t) if t.is_file() => out.push(e.path()),
            _ => {}
        }
    }
    out
}

/// Everything about one layer, player and console that decides what gets prepared.
pub struct Subject {
    pub inst: Install,
    pub kind: Kind,
    pub player: Player,
    pub console: String,
}

/// What a preparation is made for: each name with its value now.
fn facts(st: &AppState, s: &Subject) -> BTreeMap<String, String> {
    let cfg = st.cfg.lock().unwrap().clone();
    let kinds = st.kinds.lock().unwrap().clone();
    let pp = PlayerPaths::new(&cfg.players_root(&st.root), &s.player.id);
    let exe = st.root.resolve(&s.inst.exe);
    let exe_dir = exe.parent().unwrap_or(Path::new(".")).to_path_buf();
    let info = info(&s.kind);
    let mut f = BTreeMap::new();
    f.insert("exe".to_string(), sha_of(&exe));
    f.insert("console".into(), s.console.clone());
    f.insert("game".into(), st.root.resolve(&cfg.game_dir).display().to_string());
    if !info.recorded.is_empty() {
        let there = st.root.resolve(&s.inst.cache_dir).join(&info.recorded).is_file();
        f.insert(RECORDED.into(), if there { "yes" } else { "no" }.into());
    }
    f.insert("d3d12".into(), sha_of(&exe_dir.join("D3D12").join("D3D12Core.dll")));
    if let Some((gpu, _)) = setup::main_gpu() {
        f.insert("card".into(), gpu.name);
        f.insert("driver".into(), gpu.driver_version);
    }
    if !s.inst.shader_replace.trim().is_empty() {
        f.insert("replacements".into(), listing(&st.root.resolve(&s.inst.shader_replace)));
    }
    let (_, values) = crate::model::effective(&st.root, &cfg, &s.player);
    for k in &info.settings {
        let v = values.get(k).map(String::as_str).unwrap_or("default");
        f.insert(format!("setting:{k}"), v.to_string());
    }
    // The variables Play would send, but for the folders (which have facts of their own, or
    // don't matter) and those the type file says change nothing.
    let (_, env) = assemble(
        std::iter::empty(),
        &Parts {
            cfg: &cfg,
            root: &st.root,
            kinds: &kinds,
            inst: &s.inst,
            kind: &s.kind,
            player: &s.player,
            mode: Mode::Play,
            data_dir: &pp.data(),
            player_mods: &pp.mods(),
            version: caps::version(&st.root, &s.inst, &s.kind),
            dlss5_env: &[],
            args: &[],
            extra_env: &[],
        },
    );
    f.extend(matters(&s.kind, &info, env));
    f
}

/// The variables of a start that decide what is prepared, as facts.
fn matters(kind: &Kind, info: &PrepareInfo, env: Vec<(String, String)>) -> Vec<(String, String)> {
    let folders: Vec<&str> = ["game", "cache", "data", "bindings", "shaderReplace"]
        .iter()
        .filter_map(|r| kind.path_env(r))
        .collect();
    let ignored = |k: &str| {
        info.ignore_env.iter().any(|i| match i.strip_suffix('*') {
            Some(start) => k.starts_with(start),
            None => k == i,
        })
    };
    // Of the rows of a start only the ones a preparation goes by count, as the settings they are.
    let (rows, env): (Vec<_>, Vec<_>) = env
        .into_iter()
        .partition(|(k, _)| kind.start_rows.as_ref().is_some_and(|r| r.env.eq_ignore_ascii_case(k)));
    let mut out: Vec<(String, String)> = vec![];
    if let Some(r) = &kind.start_rows {
        for row in rows.iter().flat_map(|(_, v)| v.split(r.join.as_str())) {
            let row = row.trim();
            let Some((key, value)) = row.strip_prefix(r.force.as_str()).unwrap_or(row).split_once('=') else { continue };
            if info.settings.iter().any(|s| s == key) || kind.launch_options.iter().any(|o| o.key == key && o.reprepare) {
                out.push((format!("setting:{key}"), value.to_string()));
            }
        }
    }
    let vars = env.into_iter()
        .map(|(k, v)| (k.to_ascii_uppercase(), v))
        .filter(|(k, _)| kind.prefixes.iter().any(|p| k.starts_with(&format!("{p}_"))))
        .filter(|(k, _)| !folders.contains(&k.as_str()) && !ignored(k))
        .map(|(k, v)| (format!("env:{k}"), v));
    out.extend(vars);
    out
}

const RECORDED: &str = "recorded";

/// What differs between two sets of facts, in words, each thing once.
fn changes(was: &BTreeMap<String, String>, now: &BTreeMap<String, String>) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for k in was.keys().chain(now.keys()) {
        // The card is read from Windows, which can fail: that is not a change.
        let unread = matches!(k.as_str(), "card" | "driver") && (!was.contains_key(k) || !now.contains_key(k));
        // Only a list that has come since; an older record doesn't say.
        let no_news = k == RECORDED && was.get(k).map(String::as_str) != Some("no");
        if was.get(k) == now.get(k) || unread || no_news {
            continue;
        }
        let text = match k.split_once(':') {
            Some(("setting", name)) => tr!("prepare.changed_setting", name = name.replace('_', " ")),
            Some((_, name)) => tr!("prepare.changed_env", name = name),
            None => match k.as_str() {
                "exe" => tr!("prepare.changed_exe").to_string(),
                "console" => tr!("prepare.changed_console").to_string(),
                "game" => tr!("prepare.changed_game").to_string(),
                "card" => tr!("prepare.changed_card").to_string(),
                "driver" => tr!("prepare.changed_driver").to_string(),
                RECORDED => tr!("prepare.changed_recorded").to_string(),
                "replacements" => tr!("prepare.changed_replacements").to_string(),
                _ => tr!("prepare.changed_d3d12").to_string(),
            },
        };
        if !out.contains(&text) {
            out.push(text);
        }
    }
    out
}

/// A record against how things are now. `emptied`: the layer's cache folder holds nothing.
fn compare(rec: Option<&Record>, now: &BTreeMap<String, String>, emptied: bool, two: bool) -> Status {
    let mut s = Status {
        state: "none",
        choice: String::new(),
        date: String::new(),
        changed: vec![],
        two,
        nothing: false,
        no_drawn: false,
        filled: false,
        notes: vec![],
    };
    let Some(r) = rec.filter(|_| !emptied) else { return s };
    s.choice = r.choice.clone();
    s.date = r.date.clone();
    s.changed = changes(&r.facts, now);
    s.notes = r.steps.iter().filter(|x| x.state != StepState::Done && !x.note.is_empty()).map(|x| x.note.clone()).collect();
    s.state = if !s.changed.is_empty() {
        "stale"
    } else if r.complete {
        "ready"
    } else {
        "partly"
    };
    s
}

fn load(root: &Root, s: &Subject) -> Option<Record> {
    read_json(&record_path(root, &s.player.id, &s.inst.id, &s.console)).ok()
}

pub(crate) fn cache_is_empty(root: &Root, inst: &Install) -> bool {
    let dir = root.resolve(&inst.cache_dir);
    inst.cache_dir.trim().is_empty() || std::fs::read_dir(dir).map_or(true, |d| d.flatten().all(|f| f.file_name() == IN_CACHE))
}

fn in_cache(root: &Root, inst: &Install) -> Vec<Record> {
    if inst.cache_dir.trim().is_empty() {
        return vec![];
    }
    read_json::<InCache>(&root.resolve(&inst.cache_dir).join(IN_CACHE)).unwrap_or_default().records
}

/// Adds a finished preparation to those kept in the cache folder; it replaces the one like it.
fn keep_in_cache(root: &Root, inst: &Install, r: &Record) -> Result<()> {
    if cache_is_empty(root, inst) {
        return Ok(());
    }
    let mut records = in_cache(root, inst);
    records.retain(|x| x.choice != r.choice || x.facts != r.facts);
    records.insert(0, r.clone());
    records.truncate(KEPT_IN_CACHE);
    write_json(&root.resolve(&inst.cache_dir).join(IN_CACHE), &InCache { version: 1, records }, false)
}

/// The record that says most about how things are now: this copy's own when it is up to date, else
/// a finished one from the cache folder that matches in everything, `full` before `quick`.
fn best(own: Option<Record>, kept: Vec<Record>, now: &BTreeMap<String, String>) -> Option<Record> {
    if own.as_ref().is_some_and(|r| r.complete && changes(&r.facts, now).is_empty()) {
        return own;
    }
    let mut fits: Vec<Record> = kept.into_iter().filter(|r| r.complete && same(&r.facts, now)).collect();
    fits.sort_by_key(|r| r.choice != "full");
    fits.into_iter().next().or(own)
}

/// As `changes` finds none, but a card or driver that can't be read doesn't pass either: the
/// folder may have come from another PC.
fn same(was: &BTreeMap<String, String>, now: &BTreeMap<String, String>) -> bool {
    changes(was, now).is_empty() && ["card", "driver"].iter().all(|k| was.contains_key(*k) && was.get(*k) == now.get(*k))
}

pub fn status(st: &AppState, s: &Subject) -> Status {
    let i = info(&s.kind);
    let (own, kept) = (load(&st.root, s), in_cache(&st.root, &s.inst));
    // Nothing recorded: no need to read the exe or the card.
    let now = if own.is_some() || !kept.is_empty() { facts(st, s) } else { BTreeMap::new() };
    let rec = best(own, kept, &now);
    let emptied = cache_is_empty(&st.root, &s.inst);
    let mut out = compare(rec.as_ref(), &now, emptied, i.quick != i.full);
    out.nothing = i.quick.is_empty();
    out.filled = out.state == "none" && !out.nothing && !emptied;
    if out.state == "ready" && now.get(RECORDED).is_some_and(|r| r == "no") {
        out.notes.push(tr!("prepare.no_game_yet").to_string());
    }
    out.no_drawn = out.two && s.kind.pipeline_library && !crate::pipelines::drawn_known(&st.root, &s.inst);
    out
}

/// The steps to run now: those a stopped job of the same choice finished stay finished.
fn resume(mut steps: Vec<Step>, rec: Option<&Record>, choice: &str, now: &BTreeMap<String, String>) -> Vec<Step> {
    let Some(r) = rec.filter(|r| !r.complete && r.choice == choice && changes(&r.facts, now).is_empty()) else {
        return steps;
    };
    for s in &mut steps {
        // Checks and known pipelines are quick, and may have changed.
        if matches!(s.id.as_str(), "check" | "reference" | "seed") {
            continue;
        }
        match r.steps.iter().find(|x| x.id == s.id && x.state.finished()) {
            Some(x) => *s = x.clone(),
            // What comes after an unfinished step is run again too.
            None => break,
        }
    }
    steps
}

// ---------- running it ----------

/// Runs the waiting steps in order and stops at the first that didn't finish. `run` does one
/// step; `stopping` is asked before and after each; `show` is told of every change.
fn run_steps(
    steps: &mut [Step],
    mut run: impl FnMut(&str) -> (StepState, String),
    stopping: impl Fn() -> bool,
    mut show: impl FnMut(&[Step]),
) -> bool {
    for i in 0..steps.len() {
        if steps[i].state != StepState::Waiting {
            continue;
        }
        if stopping() {
            steps[i].state = StepState::Stopped;
            show(steps);
            return false;
        }
        steps[i].state = StepState::Running;
        show(steps);
        let (mut state, mut note) = run(&steps[i].id.clone());
        if stopping() && !state.finished() {
            state = StepState::Stopped;
            note = tr!("prepare.stopped").into();
        }
        steps[i].state = state;
        steps[i].note = note;
        show(steps);
        if !state.finished() {
            return false;
        }
    }
    true
}

/// Starts the job. `choice`: `quick`, `full`, or `mode:` and a preload mode's id (which leaves no record).
/// A mode's own id can be `full` too, so it never goes without the `mode:`.
pub fn start(app: tauri::AppHandle, st: Arc<AppState>, s: Subject, choice: String) -> Result<Job> {
    crate::layerdata::take_list(&st.root, &s.inst, &s.kind);
    let needs_list = !crate::layerdata::reference_ini(&st.root, &s.inst).is_file();
    let steps = plan(&s.kind, &choice, needs_list)?;
    let keeps = choice == "quick" || choice == "full";
    let mut slot = st.job.lock().unwrap();
    if slot.as_ref().is_some_and(|j| j.ok.is_none()) || st.run.lock().unwrap().is_some() {
        bail!(tr!("prepare.already_running"));
    }
    let job = Job {
        player_id: s.player.id.clone(),
        install_id: s.inst.id.clone(),
        install_name: s.inst.name.clone(),
        choice: choice.clone(),
        steps,
        stopping: false,
        ok: None,
    };
    *slot = Some(job.clone());
    drop(slot);
    let shown = job.clone();
    std::thread::spawn(move || {
        let _awake = crate::procs::KeepAwake::hold();
        // The first start puts shared files in the layer's folder. They have to be there before the
        // facts are read, or the layer would count as changed as soon as it is ready.
        let cfg = st.cfg.lock().unwrap().clone();
        crate::libraries::place(&st.root, &cfg, &s.kind, &s.inst);
        let now = facts(&st, &s);
        let mut steps = job.steps;
        if keeps && !cache_is_empty(&st.root, &s.inst) {
            steps = resume(steps, load(&st.root, &s).as_ref(), &choice, &now);
        }
        let path = record_path(&st.root, &s.player.id, &s.inst.id, &s.console);
        let save = |steps: &[Step], complete: bool| {
            let any = steps.iter().any(|x| x.state != StepState::Waiting && !matches!(x.id.as_str(), "check" | "reference" | "seed"));
            if !keeps || !any {
                return;
            }
            let r = Record {
                version: 1,
                choice: choice.clone(),
                date: now_iso(),
                complete,
                steps: steps.to_vec(),
                facts: now.clone(),
            };
            if let Err(x) = write_json(&path, &r, false) {
                crate::log(&st.root, &format!("prepare: the record wasn't saved: {x:#}"));
            }
            if complete {
                if let Err(x) = keep_in_cache(&st.root, &s.inst, &r) {
                    crate::log(&st.root, &format!("prepare: the record wasn't saved in the cache folder: {x:#}"));
                }
            }
        };
        let ok = run_steps(
            &mut steps,
            |id| match one(&app, &st, &s, id) {
                Ok(r) => r,
                Err(x) => (StepState::Failed, format!("{x:#}")),
            },
            || st.job.lock().unwrap().as_ref().is_some_and(|j| j.stopping),
            |steps| {
                save(steps, false);
                let j = {
                    let mut slot = st.job.lock().unwrap();
                    let Some(j) = slot.as_mut() else { return };
                    j.steps = steps.to_vec();
                    j.clone()
                };
                let _ = app.emit("prepare", j);
            },
        );
        save(&steps, ok);
        crate::log(
            &st.root,
            &format!(
                "prepare {choice} {}: finished={ok} ({})",
                s.inst.name,
                steps.iter().map(|x| format!("{} {:?}", x.id, x.state)).collect::<Vec<_>>().join(", ")
            ),
        );
        let j = {
            let mut slot = st.job.lock().unwrap();
            let Some(j) = slot.as_mut() else { return };
            j.ok = Some(ok);
            j.clone()
        };
        let _ = app.emit("prepare", j);
    });
    Ok(shown)
}

/// One step, start to end.
fn one(app: &tauri::AppHandle, st: &Arc<AppState>, s: &Subject, id: &str) -> Result<(StepState, String)> {
    let cfg = st.cfg.lock().unwrap().clone();
    match id {
        "check" => {
            let ids = ["gpu", "driver", "gamefiles", "memory", "nvprofile"].map(String::from);
            let ctx = setup::Ctx {
                root: &st.root,
                install: Some(&s.inst),
                kind: Some(&s.kind),
                game_dir: st.root.resolve(&cfg.game_dir),
                game_exe_name: cfg.game_exe_name.clone(),
            };
            let found = setup::run(&ids, &ctx);
            let mut bad: Vec<String> = found
                .iter()
                .filter(|c| matches!(c.status, setup::Status::Bad | setup::Status::Warn))
                .map(|c| format!("{}: {}", c.title, c.detail))
                .collect();
            if crate::run::dlss5_not_ready(&st.root, &s.kind, &s.inst, &s.player) {
                bad.push(tr!("prepare.dlss5_not_ready").to_string());
            }
            // Only missing game files make the rest pointless.
            let stops = found.iter().any(|c| c.id == "gamefiles" && c.status == setup::Status::Bad);
            Ok(match (stops, bad.is_empty()) {
                (true, _) => (StepState::Failed, bad.join("\n")),
                (false, true) => (StepState::Done, String::new()),
                (false, false) => (StepState::Warned, bad.join("\n")),
            })
        }
        "seed" => {
            let n = crate::pipelines::seed(&st.root, &s.inst)?;
            Ok((StepState::Done, tr!("prepare.pipelines_added", n = n)))
        }
        tool => {
            let cache = (!s.inst.cache_dir.trim().is_empty()).then(|| st.root.resolve(&s.inst.cache_dir));
            let version = caps::version(&st.root, &s.inst, &s.kind);
            let tool = s.kind.tool_for(tool, version, cache.as_deref());
            let tool = tool.as_str();
            let kind = s.kind.for_tool(tool);
            let takes_console = tool.starts_with("translate")
                && s.kind.translate_capabilities.is_some()
                && caps::probe(&st.root, &st.root.resolve(&s.inst.exe), &s.kind).console_flag;
            let (mode, args, extra_env) = tool_start(&s.kind, &cfg, &st.root, &s.console, tool, takes_console)?;
            let (tx, rx) = std::sync::mpsc::channel();
            crate::run::start(
                app.clone(),
                st.clone(),
                Launch {
                    mode,
                    install: s.inst.clone(),
                    kind: kind.clone(),
                    player: s.player.clone(),
                    args,
                    extra_env,
                    idle: false,
                    ended: Some(tx),
                },
            )?;
            let ended = rx.recv().context(tr!("prepare.lost_the_run"))?;
            let text = crate::util::read_text(Path::new(&ended.log)).unwrap_or_default();
            let has_list = crate::layerdata::reference_ini(&st.root, &s.inst).is_file();
            Ok(judge(&kind, &ended, &text, has_list))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::Kinds;

    fn step(id: &str, state: StepState) -> Step {
        Step { id: id.into(), state, note: String::new() }
    }
    fn ids(s: &[Step]) -> Vec<&str> {
        s.iter().map(|x| x.id.as_str()).collect()
    }
    fn facts_of(list: &[(&str, &str)]) -> BTreeMap<String, String> {
        list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }
    fn ended(mode: Mode, code: i32) -> RunEnded {
        RunEnded::bare(mode, Some(code))
    }

    #[test]
    fn every_type_has_a_quick_and_a_full_and_their_steps_exist() {
        let kinds = Kinds::built_in();
        let t = tempfile::tempdir().unwrap();
        let root = Root { exe_dir: t.path().into(), root: t.path().into(), portable: true };
        for (id, k) in &kinds.kinds {
            for c in ["quick", "full"] {
                for s in layer_steps(k, c).unwrap() {
                    tool_start(k, &Default::default(), &root, "", &s, false).unwrap_or_else(|e| panic!("{id} {c} {s}: {e}"));
                }
            }
            for w in &info(k).warnings {
                regex::Regex::new(w).unwrap();
            }
        }
        let v = &kinds.kinds["vodka"];
        assert_eq!(ids(&plan(v, "quick", true).unwrap()), ["check", "reference", "seed", "translate:balanced", "preload"]);
        assert_eq!(ids(&plan(v, "full", false).unwrap()), ["check", "seed", "translate:full", "preload"]);
        assert_eq!(ids(&plan(v, "mode:fast", false).unwrap()), ["check", "seed", "translate:fast"]);
        assert_eq!(ids(&plan(v, "mode:full", false).unwrap()), ["check", "seed", "translate:full"]);
        assert!(plan(v, "fast", false).is_err());
        assert_eq!(ids(&plan(&kinds.kinds["darner"], "full", true).unwrap()), ["check", "preload:all"]);
    }

    #[test]
    fn lmb_uses_its_own_command_when_it_can() {
        let kinds = Kinds::built_in();
        let k = &kinds.kinds["larp-more-better"];
        let t = tempfile::tempdir().unwrap();
        let new = Some((0, 8, 1));
        // No list of pipelines yet, no cache folder, or too old: the start that preloads.
        assert_eq!(k.tool_for("run:essential", new, Some(t.path())), "preload");
        assert_eq!(k.tool_for("run:essential", new, None), "preload");
        std::fs::create_dir_all(t.path().join("pipelines")).unwrap();
        std::fs::write(t.path().join("pipelines").join("created-pipelines.bin"), "x").unwrap();
        assert_eq!(k.tool_for("run:essential", Some((0, 6, 3)), Some(t.path())), "preload");
        assert_eq!(k.tool_for("run:full", new, Some(t.path())), "run:full");
        let c = k.for_tool("run:full");
        let mut e = ended(Mode::Preload, 0);
        assert_eq!(judge(&c, &e, "", true).0, StepState::Failed, "it never said it was finished");
        e.finished = true;
        assert_eq!(judge(&c, &e, "precompile: compiled=5 made=5", true).0, StepState::Done);
        assert_eq!(judge(&c, &e, "precompile: warning: the workers compiled for two", true).0, StepState::Warned);
    }

    /// The variables and arguments of one of a type's tools, with these options.
    fn started(kinds: &Kinds, id: &str, tool: &str, options: &[(&str, &str)], root: &Root) -> (Vec<String>, BTreeMap<String, String>) {
        let kind = &kinds.kinds[id];
        let cfg = crate::store::Config { game_dir: "G:\\Game".into(), game_exe_name: "game.exe".into(), ..Default::default() };
        let inst = Install { kind: id.into(), exe: "x\\x.exe".into(), cache_dir: "C:\\c".into(), ..Default::default() };
        let player = Player { options: facts_of(options), ..Default::default() };
        let (mode, args, extra) = tool_start(kind, &cfg, root, "series-x", tool, false).unwrap();
        let (args, env) = assemble(
            std::iter::empty(),
            &Parts {
                cfg: &cfg, root, kinds, inst: &inst, kind: &kind.for_tool(tool), player: &player, mode,
                data_dir: Path::new("P:\\d"), player_mods: Path::new("P:\\m"), version: None,
                dlss5_env: &[], args: &args, extra_env: &extra,
            },
        );
        (args, env.into_iter().collect())
    }

    /// Suspect and Victory make everything again when a variable differs between preparing and
    /// playing: whatever is chosen, both get the same ones.
    #[test]
    fn suspect_and_victory_are_prepared_with_what_they_are_played_with() {
        let kinds = Kinds::built_in();
        let t = tempfile::tempdir().unwrap();
        let root = Root { exe_dir: t.path().into(), root: t.path().into(), portable: true };
        for (id, tools) in [("victory-suspect", ["preload", "run:drawn"]), ("victory", ["preload", "preload"])] {
            let every: Vec<(&str, &str)> = kinds.kinds[id]
                .launch_options
                .iter()
                .map(|o| (o.key.as_str(), o.choices.first().map_or("5", |c| c.value.as_str())))
                .collect();
            for options in [&every[..], &[]] {
                let (_, play) = started(&kinds, id, "play", options, &root);
                for tool in tools {
                    let (args, mut env) = started(&kinds, id, tool, options, &root);
                    assert_eq!(args.len(), 1, "a command of its own, with nothing added: {args:?}");
                    assert_eq!(env.remove("SUSPECT_PREPARE_DRAWN").is_some(), tool == "run:drawn");
                    assert_eq!(env, play, "{id} {tool}");
                }
            }
        }
        let (args, env) = started(&kinds, "victory-suspect", "play", &[("resolution", "2560x1440"), ("skip_intro", "skip"), ("upscaler", "dlss"), ("vignette", "off"), ("stream_budget_mb", "6000")], &root);
        assert_eq!(args[2..].join(" "), "--execute --console series-x --stream-budget 6000 -- -skipToIIS");
        assert_eq!(env["VICTORY_F10_START"], "upscaler=dlss;vignette=off");
        assert_eq!((env["SUSPECT_RESOLUTION"].as_str(), env["VICTORY_RESOLUTION_SOURCE"].as_str()), ("2560x1440", "picked"));
        let old = kinds.for_version("victory-suspect", Some((1, 0, 4))).unwrap();
        assert!(old.prepare_commands["drawn"].env.contains_key("BOGDY_PREPARE_DRAWN"));
    }

    #[test]
    fn only_suspects_screen_effects_make_a_row_count() {
        let kinds = Kinds::built_in();
        let s = &kinds.kinds["victory-suspect"];
        let of = |rows: &str| matters(s, &info(s), vec![("VICTORY_F10_START".into(), rows.into()), ("VICTORY_SKIP_INTRO".into(), "1".into())]);
        assert_eq!(of("upscaler=dlss;vignette=off;gamma=11"), [("setting:vignette".to_string(), "off".to_string())]);
        assert_eq!(of("upscaler=off"), []);
        // Its preparation ends with this line; one that had nothing to make says so.
        let mut e = ended(Mode::Preload, 0);
        assert_eq!(judge(s, &e, "", true).0, StepState::Failed);
        e.finished = true;
        assert_eq!(judge(s, &e, "prepared     41000 listed, 40998 pipelines queued in 900.1 s: 0 failed", true).0, StepState::Done);
        assert_eq!(judge(s, &e, "prepared     0 listed, 0 pipelines queued in 1.0 s", true).0, StepState::Warned);
        assert!(s.preload.as_ref().unwrap().is_done("", &[]) || regex::Regex::new(&s.preload.as_ref().unwrap().done_regex[0]).unwrap().is_match("prepared     12 listed, 12 pipelines queued in 3 s"));
        assert_eq!(ids(&plan(s, "quick", false).unwrap()), ["check", "seed", "run:drawn"]);
        assert_eq!(ids(&plan(s, "full", true).unwrap()), ["check", "reference", "seed", "preload"]);
    }

    #[test]
    fn a_step_is_judged_by_what_the_layer_said() {
        let kinds = Kinds::built_in();
        let v = &kinds.kinds["vodka"];
        let mut e = ended(Mode::Translate, 0);
        assert_eq!(judge(v, &e, "", true).0, StepState::Warned, "no counts");
        e.shaders.ingest("prepared     0/0 shaders (no shader containers found)");
        assert_eq!(judge(v, &e, "", true).0, StepState::Nothing);
        e.shaders.ingest("prepared 90/100 shaders (80 cached, 10 newly translated, 5 pipelines, 10 skipped)");
        assert_eq!(judge(v, &e, "", true).0, StepState::Done);
        let text = "x\nShader preparation: 3 pipeline checks failed. These pipelines may need to compile during play.\n";
        assert_eq!(judge(v, &e, text, true).0, StepState::Warned);
        e.code = Some(2);
        assert_eq!(judge(v, &e, "", true).0, StepState::Failed);

        // A game closed by force after its finish line counts; a clean exit before it doesn't.
        let mut p = ended(Mode::Preload, 1);
        assert_eq!(judge(v, &p, "", true).0, StepState::Failed);
        p.finished = true;
        assert_eq!(judge(v, &p, "", true).0, StepState::Done);
        assert_eq!(judge(v, &ended(Mode::Preload, 0), "", true).0, StepState::Failed);
        // mandy's own command names no finish line: its exit code is all there is.
        assert_eq!(judge(&kinds.kinds["mandy"], &ended(Mode::Preload, 0), "", true).0, StepState::Done);
        assert_eq!(judge(v, &ended(Mode::Reference, 0), "", false).0, StepState::Failed);
    }

    #[test]
    fn stop_or_a_failure_runs_no_later_step() {
        for (at, result, last) in [
            ("a", StepState::Failed, StepState::Failed),
            ("a", StepState::Nothing, StepState::Nothing),
        ] {
            let mut s = vec![step("a", StepState::Waiting), step("b", StepState::Waiting)];
            let mut ran = vec![];
            let ok = run_steps(&mut s, |id| { ran.push(id.to_string()); (if id == at { result } else { StepState::Done }, String::new()) }, || false, |_| {});
            assert!(!ok && ran == ["a"] && s[0].state == last && s[1].state == StepState::Waiting);
        }
        // Stop pressed while the first runs: it ends as stopped, not failed.
        let stop = std::cell::Cell::new(false);
        let mut s = vec![step("a", StepState::Waiting), step("b", StepState::Waiting)];
        assert!(!run_steps(&mut s, |_| { stop.set(true); (StepState::Failed, String::new()) }, || stop.get(), |_| {}));
        assert_eq!((s[0].state, s[1].state), (StepState::Stopped, StepState::Waiting));
        // Pressed just as it finished: that step counts, the next doesn't start.
        stop.set(false);
        let mut s = vec![step("a", StepState::Waiting), step("b", StepState::Waiting)];
        assert!(!run_steps(&mut s, |_| { stop.set(true); (StepState::Done, String::new()) }, || stop.get(), |_| {}));
        assert_eq!((s[0].state, s[1].state), (StepState::Done, StepState::Stopped));
    }

    #[test]
    fn a_stopped_job_carries_on_only_when_nothing_changed() {
        let f = facts_of(&[("exe", "1")]);
        let rec = Record {
            choice: "quick".into(),
            steps: vec![step("check", StepState::Done), step("translate:balanced", StepState::Warned), step("preload", StepState::Stopped)],
            facts: f.clone(),
            ..Default::default()
        };
        let fresh = || vec![step("check", StepState::Waiting), step("translate:balanced", StepState::Waiting), step("preload", StepState::Waiting)];
        let states = |s: Vec<Step>| s.iter().map(|x| x.state).collect::<Vec<_>>();
        use StepState::*;
        assert_eq!(states(resume(fresh(), Some(&rec), "quick", &f)), [Waiting, Warned, Waiting]);
        assert_eq!(states(resume(fresh(), Some(&rec), "full", &f)), [Waiting, Waiting, Waiting]);
        assert_eq!(states(resume(fresh(), Some(&rec), "quick", &facts_of(&[("exe", "2")]))), [Waiting, Waiting, Waiting]);
        let done = Record { complete: true, ..rec };
        assert_eq!(states(resume(fresh(), Some(&done), "quick", &f)), [Waiting, Waiting, Waiting], "asked for again: all of it");
    }

    #[test]
    fn the_status_says_what_changed() {
        let was = facts_of(&[("exe", "1"), ("driver", "617.42"), ("setting:depth_of_field", "on"), ("env:LARP_RT", "hardware")]);
        let rec = Record { complete: true, choice: "quick".into(), facts: was.clone(), ..Default::default() };
        let state = |now: &BTreeMap<String, String>, empty| compare(Some(&rec), now, empty, true);
        assert_eq!(state(&was, false).state, "ready");
        assert_eq!(state(&was, true).state, "none", "an emptied cache");
        assert_eq!(compare(None, &was, false, true).state, "none");
        // A first game wrote down its pipelines: there is more to make now.
        let with = |v: &str| was.iter().map(|(k, x)| (k.clone(), x.clone())).chain([(RECORDED.to_string(), v.to_string())]).collect::<BTreeMap<_, _>>();
        assert_eq!(changes(&with("no"), &with("yes")).len(), 1);
        assert!(changes(&with("no"), &with("no")).is_empty() && changes(&with("yes"), &with("no")).is_empty() && changes(&was, &with("yes")).is_empty());
        let mut now = was.clone();
        now.insert("driver".into(), "620.00".into());
        now.insert("setting:depth_of_field".into(), "off".into());
        now.remove("env:LARP_RT");
        let s = state(&now, false);
        assert_eq!((s.state, s.changed.len()), ("stale", 3), "{:?}", s.changed);
        assert!(s.changed.iter().any(|c| c.contains("depth of field")) && s.changed.iter().any(|c| c.contains("LARP_RT")));
        // The card couldn't be read this time: not a change.
        let mut unread = was.clone();
        unread.remove("driver");
        assert_eq!(state(&unread, false).state, "ready");
        let part = Record { complete: false, ..rec.clone() };
        assert_eq!(compare(Some(&part), &was, false, true).state, "partly");
    }

    #[test]
    fn a_cache_another_copy_prepared_counts_only_when_everything_matches() {
        let t = tempfile::tempdir().unwrap();
        let root = Root { exe_dir: t.path().into(), root: t.path().into(), portable: true };
        let cache = t.path().join("cache");
        std::fs::create_dir(&cache).unwrap();
        let inst = Install { cache_dir: cache.display().to_string(), ..Default::default() };
        let now = facts_of(&[("exe", "1"), ("card", "A"), ("driver", "617.42"), ("setting:vignette", "on")]);
        let rec = |choice: &str, facts: &BTreeMap<String, String>| Record { version: 1, complete: true, choice: choice.into(), facts: facts.clone(), ..Default::default() };
        keep_in_cache(&root, &inst, &rec("quick", &now)).unwrap();
        assert!(in_cache(&root, &inst).is_empty(), "nothing is written to an empty cache folder");
        std::fs::write(cache.join("pipelines.bin"), "x").unwrap();
        for c in ["quick", "full", "quick"] {
            keep_in_cache(&root, &inst, &rec(c, &now)).unwrap();
        }
        let kept = in_cache(&root, &inst);
        assert_eq!(kept.len(), 2, "one for each choice");
        assert_eq!(best(None, kept.clone(), &now).unwrap().choice, "full");
        for (k, v) in [("exe", "2"), ("card", "B"), ("driver", "620.00"), ("setting:vignette", "off")] {
            let mut other = now.clone();
            other.insert(k.into(), v.into());
            assert!(best(None, kept.clone(), &other).is_none(), "{k} differs");
            // This copy's own older record still says what changed.
            assert_eq!(best(Some(rec("quick", &now)), kept.clone(), &other).unwrap().facts, now);
        }
        let mut unread = now.clone();
        unread.remove("card");
        assert!(best(None, kept.clone(), &unread).is_none(), "the card has to be known");
        let old = facts_of(&[("exe", "0"), ("card", "A"), ("driver", "617.42")]);
        assert_eq!(best(Some(rec("quick", &old)), kept, &now).unwrap().facts, now, "the cache folder's fits better");
        std::fs::remove_file(cache.join("pipelines.bin")).unwrap();
        assert!(cache_is_empty(&root, &inst), "the record alone is not a cache");
    }

    #[test]
    fn only_variables_that_change_the_shaders_count() {
        let kinds = Kinds::built_in();
        let v = &kinds.kinds["vodka"];
        let env = |k: &str| (k.to_string(), "1".to_string());
        let got = matters(v, &info(v), ["LARP_RT", "LARP_VSYNC", "LARP_MNK_BINDINGS", "LARP_DATA_DIR", "LARP_MODS_DIR", "PATH"].map(env).to_vec());
        let names: Vec<&str> = got.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(names, ["env:LARP_RT", "env:LARP_MODS_DIR"]);
    }
}
