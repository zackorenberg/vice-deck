//! Optional folder sync of one player's live saves between PCs (sync plan, 2026-12-12).
//!
//! The launcher never opens a network connection: a cloud client (Dropbox, Google Drive) or a
//! mapped drive moves the files. Layout under `<sync folder>\playthrough-sync`:
//!
//! ```text
//! format.json
//! players\<sync-id>\player.json
//! players\<sync-id>\lock.json                       a PC is playing this player
//! players\<sync-id>\snapshots\<id>\saves.zip
//! players\<sync-id>\snapshots\<id>\manifest.json    written last
//! ```
//!
//! Snapshots are written once and never changed. Each names its parent(s); a PC remembers its
//! base (the snapshot its saves came from) in `players\<id>\sync.json`. Tips are snapshots no
//! other snapshot names as a parent. A change on both sides since the base is a conflict, which
//! the user resolves by keeping one side as a whole. Every side's saves go into the local archive.
use crate::model::PlayerPaths;
use crate::saves;
use crate::util::{now_stamp, read_json, sha256_file, slugify, write_json};
use anyhow::{Context, Result, bail};
use chrono::{DateTime, FixedOffset};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub const FORMAT: u32 = 1;
/// Snapshots kept per player in the sync folder; older ones move to its `_to_delete`.
pub const KEEP_SNAPSHOTS: usize = 30;
/// A snapshot still incomplete after this long is ignored (left by a crash mid-push).
const WAITING_GIVE_UP: Duration = Duration::from_secs(3600);
/// How long `play` accepts a `prepare` that took the lock.
const PREPARED_FOR: i64 = 600;

#[derive(Clone, Debug)]
pub struct Machine {
    pub id: String,
    pub name: String,
}

/// Where sync files go and who this PC is.
pub struct Ctx {
    /// `<sync folder>\playthrough-sync`
    pub dir: PathBuf,
    pub machine: Machine,
    /// Launcher root, for `logs\sync.log` and `_to_delete`.
    pub root: PathBuf,
    /// Seconds to wait after writing the lock before checking it again.
    pub lock_wait: Duration,
}

/// What the launcher keeps from the player's backups settings, for the backup made before a pull.
pub struct Keep<'a> {
    pub count: usize,
    pub pinned: &'a [String],
}

pub fn now_tz() -> String {
    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

fn parse_time(s: &str) -> Option<DateTime<FixedOffset>> {
    DateTime::parse_from_rfc3339(s).ok()
}

fn rand_hex(n: usize) -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
    );
    h.write_u32(std::process::id());
    format!("{:016x}", h.finish())[..n].to_string()
}

pub fn new_machine_id() -> String {
    format!("{}{}", rand_hex(16), rand_hex(16))
}

// ---------- files ----------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SlotSum {
    pub name: String,
    pub hash: String,
    pub title: Option<String>,
    pub percent: Option<f64>,
    pub saved: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Manifest {
    pub version: u32,
    pub format: u32,
    pub id: String,
    pub parents: Vec<String>,
    pub machine_id: String,
    pub machine: String,
    pub created: String,
    pub session_start: String,
    pub session_end: String,
    /// session, share, resolve or sync-now
    pub kind: String,
    pub zip_sha256: String,
    pub zip_size: u64,
    pub slots: Vec<SlotSum>,
    pub furthest: Option<f64>,
    pub summary: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LockInfo {
    pub version: u32,
    pub machine_id: String,
    pub machine: String,
    pub since: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RemotePlayer {
    pub version: u32,
    pub name: String,
    pub created: String,
    pub created_by: String,
}

/// `players\<id>\sync.json`: this PC's view of a shared player.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Local {
    pub version: u32,
    pub base: String,
    /// Slot name → blob-0 hash at the base.
    pub base_slots: BTreeMap<String, String>,
    /// Snapshots made on this PC that are not in the sync folder yet (in `sync-out`).
    pub pending: Vec<String>,
    /// Snapshot ids whose zip already matched its manifest.
    pub verified: Vec<String>,
    pub session_start: String,
    /// When `prepare` took the lock for a launch.
    pub prepared: String,
}

fn local_path(pp: &PlayerPaths) -> PathBuf {
    pp.dir.join("sync.json")
}
fn out_dir(pp: &PlayerPaths) -> PathBuf {
    pp.dir.join("sync-out")
}
fn tmp_dir(pp: &PlayerPaths) -> PathBuf {
    pp.dir.join("sync-tmp")
}

pub fn load_local(pp: &PlayerPaths) -> Local {
    read_json(&local_path(pp)).unwrap_or(Local {
        version: 1,
        ..Default::default()
    })
}

fn save_local(pp: &PlayerPaths, l: &Local) -> Result<()> {
    let mut l = l.clone();
    l.version = 1;
    write_json(&local_path(pp), &l, false)
}

impl Ctx {
    fn player_dir(&self, sync_id: &str) -> PathBuf {
        self.dir.join("players").join(sync_id)
    }
    fn snaps(&self, sync_id: &str) -> PathBuf {
        self.player_dir(sync_id).join("snapshots")
    }
    pub fn log(&self, msg: &str) {
        use std::io::Write;
        let p = self.root.join("logs").join("sync.log");
        let _ = fs::create_dir_all(p.parent().unwrap());
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(p) {
            let _ = writeln!(f, "{} {msg}", crate::util::now_iso());
        }
    }

    /// The folder is there and readable, and its format is one this launcher reads.
    pub fn reachable(&self) -> Result<()> {
        let parent = self.dir.parent().unwrap_or(&self.dir);
        if !parent.is_dir() {
            bail!("The sync folder {} can't be reached.", parent.display());
        }
        let f = self.dir.join("format.json");
        if !f.exists() {
            fs::create_dir_all(self.dir.join("players"))
                .with_context(|| format!("creating {}", self.dir.display()))?;
            write_json(
                &f,
                &serde_json::json!({"version": 1, "format": FORMAT}),
                false,
            )?;
        }
        let v: serde_json::Value = serde_json::from_str(&crate::util::read_text(&f)?)
            .with_context(|| format!("reading {}", f.display()))?;
        if v.get("format").and_then(|x| x.as_u64()).unwrap_or(1) > FORMAT as u64 {
            bail!(
                "The sync folder was written by a newer launcher. Update the launcher on this PC."
            );
        }
        fs::read_dir(self.dir.join("players"))
            .with_context(|| format!("reading {}", self.dir.display()))?;
        Ok(())
    }
}

// ---------- snapshots ----------

pub fn slot_sums(saves: &Path) -> Result<Vec<SlotSum>> {
    Ok(saves::slots(saves)?
        .into_iter()
        .map(|s| SlotSum {
            hash: s.hash,
            title: s.info.as_ref().map(|i| i.title.clone()),
            percent: s.info.as_ref().and_then(|i| i.percent),
            saved: s.info.as_ref().and_then(|i| i.saved.clone()),
            name: s.name,
        })
        .collect())
}

fn slot_map(s: &[SlotSum]) -> BTreeMap<String, String> {
    s.iter().map(|s| (s.name.clone(), s.hash.clone())).collect()
}

fn furthest(s: &[SlotSum]) -> Option<f64> {
    s.iter().filter_map(|s| s.percent).reduce(f64::max)
}

#[derive(Clone, Debug)]
struct Waiting {
    machine: Option<String>,
}

struct Scan {
    complete: BTreeMap<String, Manifest>,
    waiting: Vec<Waiting>,
}

fn dir_age(p: &Path) -> Duration {
    fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .unwrap_or_default()
}

/// Read every snapshot. One counts only when its manifest is there and its zip's size and
/// SHA-256 match it; a zip that can't be read yet (cloud file still arriving) counts as waiting.
fn scan(ctx: &Ctx, sync_id: &str, local: &mut Local) -> Result<Scan> {
    let mut out = Scan {
        complete: BTreeMap::new(),
        waiting: vec![],
    };
    let dir = ctx.snaps(sync_id);
    let Ok(rd) = fs::read_dir(&dir) else {
        return Ok(out);
    };
    let known: HashSet<String> = local.verified.iter().cloned().collect();
    for e in rd.flatten() {
        let p = e.path();
        if !p.is_dir() {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        let stale = dir_age(&p) > WAITING_GIVE_UP;
        if name.ends_with(".partial") {
            if !stale {
                out.waiting.push(Waiting { machine: None });
            }
            continue;
        }
        let m: Option<Manifest> = read_json(&p.join("manifest.json")).ok();
        let Some(m) = m.filter(|m| m.id == name) else {
            if !stale {
                out.waiting.push(Waiting { machine: None });
            }
            continue;
        };
        if m.format > FORMAT {
            bail!(
                "A snapshot from {} needs a newer launcher. Update the launcher on this PC.",
                m.machine
            );
        }
        let ok = known.contains(&name) || {
            let zip = p.join("saves.zip");
            fs::metadata(&zip).map(|md| md.len()).ok() == Some(m.zip_size)
                && m.zip_size > 0
                && sha256_file(&zip).ok().as_deref() == Some(m.zip_sha256.as_str())
        };
        if ok {
            if !known.contains(&name) {
                local.verified.push(name.clone());
            }
            out.complete.insert(name, m);
        } else if !stale {
            out.waiting.push(Waiting {
                machine: Some(m.machine.clone()),
            });
        }
    }
    Ok(out)
}

fn tips(complete: &BTreeMap<String, Manifest>) -> Vec<String> {
    let named: HashSet<&String> = complete.values().flat_map(|m| m.parents.iter()).collect();
    let mut t: Vec<String> = complete
        .keys()
        .filter(|k| !named.contains(k))
        .cloned()
        .collect();
    t.sort_by(|a, b| created(&complete[b]).cmp(&created(&complete[a])));
    t
}

fn created(m: &Manifest) -> Option<DateTime<FixedOffset>> {
    parse_time(&m.created)
}

fn ancestors(complete: &BTreeMap<String, Manifest>, id: &str) -> HashSet<String> {
    let mut seen = HashSet::new();
    let mut stack = vec![id.to_string()];
    while let Some(x) = stack.pop() {
        if !seen.insert(x.clone()) {
            continue;
        }
        if let Some(m) = complete.get(&x) {
            stack.extend(m.parents.iter().cloned());
        }
    }
    seen
}

/// Write a snapshot of `saves` into `sync-out\<id>`; it becomes pending until uploaded.
fn make_snapshot(
    ctx: &Ctx,
    pp: &PlayerPaths,
    parents: Vec<String>,
    kind: &str,
    session_start: &str,
    summary: &str,
) -> Result<Manifest> {
    let id = format!(
        "{}-{}-{}",
        chrono::Utc::now().format("%Y%m%d-%H%M%S"),
        slugify(&ctx.machine.name),
        rand_hex(6)
    );
    let dir = out_dir(pp).join(&id);
    fs::create_dir_all(&dir)?;
    let zip = dir.join("saves.zip");
    saves::zip_saves(&pp.saves(), &zip)?;
    let slots = slot_sums(&pp.saves())?;
    let m = Manifest {
        version: 1,
        format: FORMAT,
        id: id.clone(),
        parents,
        machine_id: ctx.machine.id.clone(),
        machine: ctx.machine.name.clone(),
        created: now_tz(),
        session_start: session_start.to_string(),
        session_end: if kind == "session" {
            now_tz()
        } else {
            String::new()
        },
        kind: kind.into(),
        zip_sha256: sha256_file(&zip)?,
        zip_size: fs::metadata(&zip)?.len(),
        furthest: furthest(&slots),
        slots,
        summary: summary.into(),
    };
    write_json(&dir.join("manifest.json"), &m, false)?;
    Ok(m)
}

/// Copy a pending snapshot into the sync folder: into `<id>.partial`, manifest last, then rename.
fn upload(ctx: &Ctx, pp: &PlayerPaths, sync_id: &str, id: &str) -> Result<()> {
    let src = out_dir(pp).join(id);
    let snaps = ctx.snaps(sync_id);
    fs::create_dir_all(&snaps)?;
    let dest = snaps.join(id);
    if !dest.exists() {
        let part = snaps.join(format!("{id}.partial"));
        let _ = fs::remove_dir_all(&part);
        fs::create_dir_all(&part)?;
        fs::copy(src.join("saves.zip"), part.join("saves.zip"))?;
        fs::copy(src.join("manifest.json"), part.join("manifest.json"))?;
        fs::rename(&part, &dest)
            .with_context(|| format!("renaming {} in the sync folder", part.display()))?;
    }
    let m: Manifest = read_json(&dest.join("manifest.json"))?;
    if sha256_file(&dest.join("saves.zip"))? != m.zip_sha256 {
        bail!("The copy of {id} in the sync folder doesn't match. It will be sent again.");
    }
    // The local copy is only a staging area: the saves are also in this PC's backups.
    let _ = fs::remove_dir_all(&src);
    Ok(())
}

fn upload_pending(ctx: &Ctx, pp: &PlayerPaths, sync_id: &str, local: &mut Local) -> Result<()> {
    for id in local.pending.clone() {
        upload(ctx, pp, sync_id, &id)?;
        local.pending.retain(|p| p != &id);
        local.verified.push(id.clone());
        ctx.log(&format!("{sync_id}: pushed {id}"));
    }
    save_local(pp, local)
}

/// Unzip a snapshot into a temporary saves folder.
fn unpack(ctx: &Ctx, pp: &PlayerPaths, sync_id: &str, id: &str) -> Result<PathBuf> {
    let t = tmp_dir(pp).join(id);
    let _ = fs::remove_dir_all(&t);
    fs::create_dir_all(&t)?;
    saves::extract_backup(&ctx.snaps(sync_id).join(id).join("saves.zip"), &t)?;
    Ok(t)
}

/// Put a snapshot's saves into the local archive, labelled with the PC it came from.
fn archive_snapshot(ctx: &Ctx, pp: &PlayerPaths, sync_id: &str, m: &Manifest) -> Result<usize> {
    let t = unpack(ctx, pp, sync_id, &m.id)?;
    let n = saves::archive(&t, &pp.library(), Some(&format!("from {}", m.machine)))?.len();
    let _ = fs::remove_dir_all(&t);
    Ok(n)
}

/// Replace the local saves with a snapshot's, after backing up and archiving the local ones.
fn replace_saves(
    ctx: &Ctx,
    pp: &PlayerPaths,
    sync_id: &str,
    m: &Manifest,
    keep: &Keep,
) -> Result<()> {
    let t = unpack(ctx, pp, sync_id, &m.id)?;
    if pp.saves().exists() {
        saves::backup(&pp.saves(), &pp.backups(), keep.count.max(1), keep.pinned)?;
        saves::archive(&pp.saves(), &pp.library(), Some("this PC"))?;
        crate::util::move_to_delete(&ctx.root, &pp.saves())?;
    }
    if let Some(d) = pp.saves().parent() {
        fs::create_dir_all(d)?;
    }
    fs::rename(&t, pp.saves())?;
    saves::archive(
        &pp.saves(),
        &pp.library(),
        Some(&format!("from {}", m.machine)),
    )?;
    Ok(())
}

// ---------- locks ----------

/// Every lock file: `lock.json` and any copy a cloud client made of it
/// (`lock (1).json`, `lock (Laptop's conflicted copy).json`).
fn locks(ctx: &Ctx, sync_id: &str) -> Vec<(PathBuf, LockInfo)> {
    let mut out = vec![];
    if let Ok(rd) = fs::read_dir(ctx.player_dir(sync_id)) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            if n.starts_with("lock") && n.ends_with(".json") {
                let info = read_json::<LockInfo>(&e.path()).unwrap_or_default();
                out.push((e.path(), info));
            }
        }
    }
    out
}

fn other_lock(ctx: &Ctx, sync_id: &str) -> Option<LockInfo> {
    locks(ctx, sync_id)
        .into_iter()
        .map(|(_, l)| l)
        .find(|l| l.machine_id != ctx.machine.id)
}

fn own_lock(ctx: &Ctx, sync_id: &str) -> bool {
    locks(ctx, sync_id)
        .iter()
        .any(|(_, l)| l.machine_id == ctx.machine.id)
}

pub fn release_lock(ctx: &Ctx, sync_id: &str) {
    for (p, l) in locks(ctx, sync_id) {
        if l.machine_id == ctx.machine.id {
            let _ = fs::remove_file(p);
        }
    }
}

/// Take the lock, wait for the cloud client, then check nobody else took it at the same time.
fn take_lock(ctx: &Ctx, sync_id: &str) -> Result<std::result::Result<(), Status>> {
    if let Some(l) = other_lock(ctx, sync_id) {
        return Ok(Err(Status::locked(l)));
    }
    let lock = LockInfo {
        version: 1,
        machine_id: ctx.machine.id.clone(),
        machine: ctx.machine.name.clone(),
        since: now_tz(),
    };
    write_json(&ctx.player_dir(sync_id).join("lock.json"), &lock, false)?;
    std::thread::sleep(ctx.lock_wait);
    let still_ours = read_json::<LockInfo>(&ctx.player_dir(sync_id).join("lock.json"))
        .is_ok_and(|l| l.machine_id == ctx.machine.id);
    if let Some(l) = other_lock(ctx, sync_id) {
        release_lock(ctx, sync_id);
        ctx.log(&format!(
            "{sync_id}: {} took the lock at the same time; backed off",
            l.machine
        ));
        let mut s = Status::locked(l);
        s.detail = format!(
            "{} tried to start this player at the same moment. Neither PC started it: press Play again on one of them.",
            s.lock_machine
        );
        return Ok(Err(s));
    }
    if !still_ours {
        release_lock(ctx, sync_id);
        return Ok(Err(Status {
            state: "lockedOther".into(),
            detail: "Another PC changed the lock at the same moment. Press Play again.".into(),
            ..Default::default()
        }));
    }
    Ok(Ok(()))
}

// ---------- status ----------

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Side {
    /// `local` or a snapshot id.
    pub id: String,
    pub machine: String,
    pub this_pc: bool,
    pub created: String,
    pub slots: Vec<SlotSum>,
    pub furthest: Option<f64>,
    pub suggested: bool,
}

/// What the card badge and the before-Play dialog show.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// off, unreachable, lockedOther, playingHere, staleOwnLock, pushPending, waiting,
    /// conflict, newer, ahead, inSync
    pub state: String,
    pub detail: String,
    pub lock_machine: String,
    pub lock_since: String,
    pub sides: Vec<Side>,
    pub can_play: bool,
}

impl Status {
    fn locked(l: LockInfo) -> Status {
        let since = parse_time(&l.since)
            .map(|t| {
                t.with_timezone(&chrono::Local)
                    .format("%a %H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        Status {
            state: "lockedOther".into(),
            detail: format!("{} is playing this player (since {since}).", l.machine),
            lock_machine: l.machine,
            lock_since: l.since,
            ..Default::default()
        }
    }
    fn simple(state: &str, detail: String, can_play: bool) -> Status {
        Status {
            state: state.into(),
            detail,
            can_play,
            ..Default::default()
        }
    }
}

enum Plan {
    UpToDate,
    /// Local saves changed since the base and nothing newer arrived: push after the session.
    Ahead,
    /// Local saves already equal this tip: record it as the base.
    Adopt(String),
    FastForward(String),
    Conflict(Vec<Side>),
}

fn local_side(ctx: &Ctx, slots: Vec<SlotSum>) -> Side {
    Side {
        id: "local".into(),
        machine: ctx.machine.name.clone(),
        this_pc: true,
        created: String::new(),
        furthest: furthest(&slots),
        slots,
        suggested: false,
    }
}

fn analyze(ctx: &Ctx, scan: &Scan, local: &Local, now: &[SlotSum]) -> Plan {
    let now_map = slot_map(now);
    let changed = if local.base.is_empty() {
        !now_map.is_empty()
    } else {
        now_map != local.base_slots
    };
    let tips = tips(&scan.complete);
    if tips.is_empty() {
        return if changed { Plan::Ahead } else { Plan::UpToDate };
    }
    if tips.len() == 1 && tips[0] == local.base {
        return if changed { Plan::Ahead } else { Plan::UpToDate };
    }
    if tips.len() == 1 {
        let t = &scan.complete[&tips[0]];
        if slot_map(&t.slots) == now_map {
            return Plan::Adopt(t.id.clone());
        }
        // A base pruned from the folder is treated as an ancestor: the saves are unchanged since
        // this PC last synced, and every side is in the archive anyway.
        let base_before = !local.base.is_empty()
            && (!scan.complete.contains_key(&local.base)
                || ancestors(&scan.complete, &t.id).contains(&local.base));
        if !changed && (base_before || local.base.is_empty()) {
            return Plan::FastForward(t.id.clone());
        }
    }
    let mut sides: Vec<Side> = vec![];
    if changed {
        sides.push(local_side(ctx, now.to_vec()));
    }
    for id in &tips {
        let m = &scan.complete[id];
        if changed && slot_map(&m.slots) == now_map {
            continue; // the local side already shows these saves
        }
        sides.push(Side {
            id: id.clone(),
            machine: m.machine.clone(),
            this_pc: m.machine_id == ctx.machine.id,
            created: m.created.clone(),
            slots: m.slots.clone(),
            furthest: m.furthest,
            suggested: false,
        });
    }
    if sides.len() < 2 {
        // Only one real side: the tips all hold what this PC has.
        return match sides.pop() {
            Some(s) if s.id != "local" => Plan::FastForward(s.id),
            _ => Plan::Ahead,
        };
    }
    let best = sides
        .iter()
        .enumerate()
        .max_by(|a, b| {
            a.1.furthest
                .unwrap_or(-1.0)
                .total_cmp(&b.1.furthest.unwrap_or(-1.0))
        })
        .map(|(i, _)| i)
        .unwrap_or(0);
    sides[best].suggested = true;
    Plan::Conflict(sides)
}

/// The card badge. Reads the folder; writes nothing but the verified-snapshot cache.
pub fn status(ctx: &Ctx, pp: &PlayerPaths, sync_id: &str, playing_here: bool) -> Status {
    let mut local = load_local(pp);
    if let Err(e) = ctx.reachable() {
        let pending = if local.pending.is_empty() {
            String::new()
        } else {
            " Saves from the last session are waiting to be sent.".into()
        };
        return Status::simple("unreachable", format!("{e:#}{pending}"), false);
    }
    if let Some(l) = other_lock(ctx, sync_id) {
        return Status::locked(l);
    }
    if playing_here {
        return Status::simple("playingHere", "Playing on this PC.".into(), false);
    }
    let base_was = local.verified.len();
    let scan = match scan(ctx, sync_id, &mut local) {
        Ok(s) => s,
        Err(e) => return Status::simple("unreachable", format!("{e:#}"), false),
    };
    if local.verified.len() != base_was {
        let _ = save_local(pp, &local);
    }
    if !local.pending.is_empty() {
        return Status::simple(
            "pushPending",
            "Saves from the last session haven't been sent yet. They go on the next launch or with Sync now.".into(),
            true,
        );
    }
    if own_lock(ctx, sync_id) {
        return Status::simple(
            "staleOwnLock",
            "This PC still holds the lock from an earlier session. It's cleared on the next launch or with Sync now.".into(),
            true,
        );
    }
    if let Some(w) = scan.waiting.first() {
        return Status::simple(
            "waiting",
            format!(
                "Waiting for saves from {} to finish copying.",
                w.machine.clone().unwrap_or("another PC".into())
            ),
            false,
        );
    }
    let now = slot_sums(&pp.saves()).unwrap_or_default();
    match analyze(ctx, &scan, &local, &now) {
        Plan::UpToDate | Plan::Adopt(_) => Status::simple("inSync", "In sync.".into(), true),
        Plan::Ahead => Status::simple(
            "ahead",
            "This PC has saves the sync folder doesn't. They're sent after the next session or with Sync now.".into(),
            true,
        ),
        Plan::FastForward(t) => Status::simple(
            "newer",
            format!(
                "Newer saves from {}. They're brought in before the next launch.",
                scan.complete[&t].machine
            ),
            true,
        ),
        Plan::Conflict(sides) => Status {
            state: "conflict".into(),
            detail: "This PC and another PC both have saves the other doesn't. Choose which to keep."
                .into(),
            sides,
            ..Default::default()
        },
    }
}

// ---------- flows ----------

fn bring_in(
    ctx: &Ctx,
    pp: &PlayerPaths,
    sync_id: &str,
    scan: &Scan,
    local: &mut Local,
    plan: &Plan,
    keep: &Keep,
) -> Result<Option<String>> {
    match plan {
        Plan::Adopt(t) => {
            local.base = t.clone();
            local.base_slots = slot_map(&scan.complete[t].slots);
            save_local(pp, local)?;
            Ok(None)
        }
        Plan::FastForward(t) => {
            let m = &scan.complete[t];
            replace_saves(ctx, pp, sync_id, m, keep)?;
            local.base = t.clone();
            local.base_slots = slot_map(&m.slots);
            save_local(pp, local)?;
            ctx.log(&format!("{sync_id}: pulled {t} from {}", m.machine));
            Ok(Some(format!("Brought in saves from {}.", m.machine)))
        }
        _ => Ok(None),
    }
}

/// Push the local saves if they changed since the base; returns the new snapshot id.
fn push_if_changed(
    ctx: &Ctx,
    pp: &PlayerPaths,
    sync_id: &str,
    local: &mut Local,
    kind: &str,
    summary: &str,
) -> Result<Option<String>> {
    push(ctx, pp, sync_id, local, kind, summary, false)
}

/// `record`: make a snapshot even with unchanged saves (to record a play session).
fn push(
    ctx: &Ctx,
    pp: &PlayerPaths,
    sync_id: &str,
    local: &mut Local,
    kind: &str,
    summary: &str,
    record: bool,
) -> Result<Option<String>> {
    let now = slot_sums(&pp.saves())?;
    let changed = if local.base.is_empty() {
        !now.is_empty()
    } else {
        slot_map(&now) != local.base_slots
    };
    if !changed && !record {
        return Ok(None);
    }
    let parents = if local.base.is_empty() {
        vec![]
    } else {
        vec![local.base.clone()]
    };
    let start = if kind == "session" {
        local.session_start.clone()
    } else {
        String::new()
    };
    let m = make_snapshot(ctx, pp, parents, kind, &start, summary)?;
    if kind == "session" {
        local.session_start.clear();
    }
    ctx.log(&format!("{sync_id}: snapshot {} made ({kind})", m.id));
    local.pending.push(m.id.clone());
    local.base = m.id.clone();
    local.base_slots = slot_map(&m.slots);
    save_local(pp, local)?;
    Ok(Some(m.id))
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Prepared {
    pub ready: bool,
    pub status: Status,
    pub notes: Vec<String>,
}

/// Before Play: clear this PC's leftover lock, send pending saves, pull newer ones, take the lock.
pub fn prepare(ctx: &Ctx, pp: &PlayerPaths, sync_id: &str, keep: &Keep) -> Result<Prepared> {
    let mut notes = vec![];
    let blocked = |s: Status| {
        Ok(Prepared {
            ready: false,
            status: s,
            notes: vec![],
        })
    };
    if let Err(e) = ctx.reachable() {
        return blocked(Status::simple(
            "unreachable",
            format!(
                "{e:#} The lock can't be checked, so this player can't start. Stop syncing it to play locally."
            ),
            false,
        ));
    }
    if let Some(l) = other_lock(ctx, sync_id) {
        return blocked(Status::locked(l));
    }
    let mut local = load_local(pp);
    upload_pending(ctx, pp, sync_id, &mut local)?;
    if own_lock(ctx, sync_id) {
        // Left by a crash on this PC: send what it saved, then clear it.
        if let Some(id) = push_if_changed(
            ctx,
            pp,
            sync_id,
            &mut local,
            "session",
            "Recovered after the launcher closed during a session",
        )? {
            upload_pending(ctx, pp, sync_id, &mut local)?;
            notes.push(format!(
                "Sent the saves left from an earlier session ({id})."
            ));
        }
        release_lock(ctx, sync_id);
    }
    // A cheap look first, so a conflict or a copy in progress refuses before the 15 s lock wait.
    let first = scan(ctx, sync_id, &mut local)?;
    if let Some(w) = first.waiting.first() {
        save_local(pp, &local)?;
        return blocked(Status::simple(
            "waiting",
            format!(
                "Saves from {} are still copying into the sync folder. Try again in a moment.",
                w.machine.clone().unwrap_or("another PC".into())
            ),
            false,
        ));
    }
    let now = slot_sums(&pp.saves())?;
    if let Plan::Conflict(sides) = analyze(ctx, &first, &local, &now) {
        save_local(pp, &local)?;
        return blocked(Status {
            state: "conflict".into(),
            detail:
                "This PC and another PC both have saves the other doesn't. Choose which to keep."
                    .into(),
            sides,
            ..Default::default()
        });
    }
    if let Err(s) = take_lock(ctx, sync_id)? {
        return blocked(s);
    }
    // Holding the lock: look again, since another PC may have finished a session meanwhile.
    let result = (|| -> Result<std::result::Result<(), Status>> {
        let scan = scan(ctx, sync_id, &mut local)?;
        if let Some(w) = scan.waiting.first() {
            return Ok(Err(Status::simple(
                "waiting",
                format!(
                    "Saves from {} are still copying into the sync folder. Try again in a moment.",
                    w.machine.clone().unwrap_or("another PC".into())
                ),
                false,
            )));
        }
        let now = slot_sums(&pp.saves())?;
        let plan = analyze(ctx, &scan, &local, &now);
        if let Plan::Conflict(sides) = plan {
            return Ok(Err(Status {
                state: "conflict".into(),
                detail: "This PC and another PC both have saves the other doesn't. Choose which to keep.".into(),
                sides,
                ..Default::default()
            }));
        }
        if let Some(n) = bring_in(ctx, pp, sync_id, &scan, &mut local, &plan, keep)? {
            notes.push(n);
        }
        Ok(Ok(()))
    })();
    match result {
        Ok(Ok(())) => {
            local.session_start = now_tz();
            local.prepared = now_tz();
            save_local(pp, &local)?;
            ctx.log(&format!("{sync_id}: lock taken by {}", ctx.machine.name));
            Ok(Prepared {
                ready: true,
                status: Status::simple("playingHere", "Ready.".into(), true),
                notes,
            })
        }
        Ok(Err(s)) => {
            release_lock(ctx, sync_id);
            save_local(pp, &local)?;
            blocked(s)
        }
        Err(e) => {
            release_lock(ctx, sync_id);
            Err(e)
        }
    }
}

/// `play` accepts a launch only right after `prepare` took the lock on this PC.
pub fn check_prepared(ctx: &Ctx, pp: &PlayerPaths, sync_id: &str) -> Result<()> {
    let local = load_local(pp);
    let fresh = parse_time(&local.prepared)
        .is_some_and(|t| (chrono::Local::now().fixed_offset() - t).num_seconds() < PREPARED_FOR);
    if !fresh || !own_lock(ctx, sync_id) {
        bail!(
            "This player is synced: the launcher has to check the sync folder first. Press Play again."
        );
    }
    Ok(())
}

/// After a session: send the saves if they changed, then release the lock.
/// If the folder can't be reached, the snapshot waits on this PC and the lock stays.
pub fn after_session(ctx: &Ctx, pp: &PlayerPaths, sync_id: &str, summary: &str) -> String {
    let mut local = load_local(pp);
    local.prepared.clear();
    let before = slot_map(&slot_sums(&pp.saves()).unwrap_or_default());
    let unchanged = !local.base.is_empty() && before == local.base_slots;
    // Record a session without save changes too (for the history), but only while the folder's
    // tip is still this PC's base: otherwise it would show up as a needless conflict.
    let record = unchanged
        && ctx.reachable().is_ok()
        && scan(ctx, sync_id, &mut local.clone())
            .is_ok_and(|s| tips(&s.complete) == vec![local.base.clone()]);
    let made = match push(ctx, pp, sync_id, &mut local, "session", summary, record) {
        Ok(m) => m,
        Err(e) => {
            ctx.log(&format!("{sync_id}: snapshot FAILED: {e:#}"));
            return format!(
                "Sync: couldn't make a snapshot ({e:#}). The lock stays until Sync now."
            );
        }
    };
    let sent = ctx
        .reachable()
        .and_then(|_| upload_pending(ctx, pp, sync_id, &mut local));
    match sent {
        Ok(()) => {
            release_lock(ctx, sync_id);
            prune(ctx, sync_id, &local);
            ctx.log(&format!("{sync_id}: session ended, lock released"));
            match made {
                Some(_) if unchanged => "Sync: session recorded, no save changes.".into(),
                Some(_) => "Sync: saves sent.".into(),
                None => "Sync: no save changes to send.".into(),
            }
        }
        Err(e) => {
            let _ = save_local(pp, &local);
            ctx.log(&format!("{sync_id}: push FAILED: {e:#}"));
            format!(
                "Sync: the sync folder can't be reached, so the saves wait on this PC and other PCs can't start this player until they're sent. Use Sync now. ({e:#})"
            )
        }
    }
}

/// Sync now: send pending and changed saves, clear this PC's leftover lock, pull newer ones.
pub fn sync_now(ctx: &Ctx, pp: &PlayerPaths, sync_id: &str, keep: &Keep) -> Result<String> {
    ctx.reachable()?;
    let mut local = load_local(pp);
    upload_pending(ctx, pp, sync_id, &mut local)?;
    let other = other_lock(ctx, sync_id);
    let mut scan_ = scan(ctx, sync_id, &mut local)?;
    let now = slot_sums(&pp.saves())?;
    let plan = analyze(ctx, &scan_, &local, &now);
    let mut said = vec![];
    match &plan {
        Plan::Conflict(_) => {
            save_local(pp, &local)?;
            bail!(
                "This PC and another PC both have saves the other doesn't. Open the player's sync dialog to choose which to keep."
            );
        }
        Plan::Ahead => {
            if let Some(l) = &other {
                bail!(
                    "{} is playing this player, so this PC's saves can't be sent now.",
                    l.machine
                );
            }
            push_if_changed(
                ctx,
                pp,
                sync_id,
                &mut local,
                "sync-now",
                "Sent with Sync now",
            )?;
            upload_pending(ctx, pp, sync_id, &mut local)?;
            said.push("Saves sent.".to_string());
        }
        _ => {
            if let Some(n) = bring_in(ctx, pp, sync_id, &scan_, &mut local, &plan, keep)? {
                said.push(n);
            }
        }
    }
    if own_lock(ctx, sync_id) {
        release_lock(ctx, sync_id);
        said.push("Cleared this PC's leftover lock.".into());
    }
    scan_ = scan(ctx, sync_id, &mut local)?;
    let _ = scan_;
    save_local(pp, &local)?;
    prune(ctx, sync_id, &local);
    if said.is_empty() {
        said.push("Already in sync.".into());
    }
    Ok(said.join(" "))
}

/// Keep one side of a conflict. Every side's saves go into this PC's archive first.
pub fn resolve(
    ctx: &Ctx,
    pp: &PlayerPaths,
    sync_id: &str,
    keep_id: &str,
    keep: &Keep,
) -> Result<String> {
    ctx.reachable()?;
    if let Some(l) = other_lock(ctx, sync_id) {
        bail!(
            "{} is playing this player. Choose once it has finished.",
            l.machine
        );
    }
    let mut local = load_local(pp);
    upload_pending(ctx, pp, sync_id, &mut local)?;
    let sc = scan(ctx, sync_id, &mut local)?;
    let now = slot_sums(&pp.saves())?;
    let Plan::Conflict(sides) = analyze(ctx, &sc, &local, &now) else {
        bail!("There's no conflict to resolve any more.");
    };
    if !sides.iter().any(|s| s.id == keep_id) {
        bail!("That choice is out of date. Open the dialog again.");
    }
    let tips: Vec<String> = tips(&sc.complete);
    if pp.saves().exists() {
        saves::archive(&pp.saves(), &pp.library(), Some("this PC"))?;
    }
    for s in sides.iter().filter(|s| s.id != "local") {
        archive_snapshot(ctx, pp, sync_id, &sc.complete[&s.id])?;
    }
    let kept_machine;
    if keep_id == "local" {
        kept_machine = ctx.machine.name.clone();
    } else {
        let m = &sc.complete[keep_id];
        replace_saves(ctx, pp, sync_id, m, keep)?;
        kept_machine = m.machine.clone();
    }
    let m = make_snapshot(
        ctx,
        pp,
        tips,
        "resolve",
        "",
        &format!("Kept the saves from {kept_machine}"),
    )?;
    local.pending.push(m.id.clone());
    local.base = m.id.clone();
    local.base_slots = slot_map(&m.slots);
    save_local(pp, &local)?;
    upload_pending(ctx, pp, sync_id, &mut local)?;
    ctx.log(&format!(
        "{sync_id}: conflict resolved, kept {kept_machine} ({})",
        m.id
    ));
    Ok(format!(
        "Kept the saves from {kept_machine}. The others are in the archive."
    ))
}

/// Remove another PC's lock (that PC crashed or lost its connection).
pub fn force_unlock(ctx: &Ctx, sync_id: &str) -> Result<String> {
    ctx.reachable()?;
    let mut n = vec![];
    for (p, l) in locks(ctx, sync_id) {
        if l.machine_id != ctx.machine.id {
            fs::remove_file(&p)?;
            n.push(l.machine);
        }
    }
    ctx.log(&format!(
        "{sync_id}: force unlock of {:?} by {}",
        n, ctx.machine.name
    ));
    Ok(if n.is_empty() {
        "No other PC held the lock.".into()
    } else {
        format!("Removed the lock held by {}.", n.join(", "))
    })
}

/// Start sharing a local player: create its folder and send the current saves.
pub fn share(ctx: &Ctx, pp: &PlayerPaths, name: &str) -> Result<String> {
    ctx.reachable()?;
    let sync_id = format!("{}-{}", slugify(name), rand_hex(6));
    let dir = ctx.player_dir(&sync_id);
    fs::create_dir_all(dir.join("snapshots"))?;
    write_json(
        &dir.join("player.json"),
        &RemotePlayer {
            version: 1,
            name: name.into(),
            created: now_tz(),
            created_by: ctx.machine.name.clone(),
        },
        false,
    )?;
    let mut local = Local {
        version: 1,
        ..Default::default()
    };
    save_local(pp, &local)?;
    push_if_changed(
        ctx,
        pp,
        &sync_id,
        &mut local,
        "share",
        "Shared from this PC",
    )?;
    upload_pending(ctx, pp, &sync_id, &mut local)?;
    ctx.log(&format!("{sync_id}: shared by {}", ctx.machine.name));
    Ok(sync_id)
}

/// Link a local player to a shared one. Its saves come in on the next launch or Sync now;
/// if it already has different saves, that's a conflict to resolve.
pub fn join(ctx: &Ctx, pp: &PlayerPaths, sync_id: &str) -> Result<()> {
    ctx.reachable()?;
    if !ctx.player_dir(sync_id).join("player.json").exists() {
        bail!("That player isn't in the sync folder.");
    }
    save_local(
        pp,
        &Local {
            version: 1,
            ..Default::default()
        },
    )?;
    ctx.log(&format!("{sync_id}: joined on {}", ctx.machine.name));
    Ok(())
}

/// Stop syncing on this PC: release its lock if it holds one and forget the base.
pub fn stop(ctx: &Ctx, pp: &PlayerPaths, sync_id: &str) {
    if ctx.reachable().is_ok() {
        release_lock(ctx, sync_id);
    }
    let p = local_path(pp);
    if p.exists() {
        let _ = fs::rename(
            &p,
            pp.dir.join(format!("sync-stopped-{}.json", now_stamp())),
        );
    }
    ctx.log(&format!("{sync_id}: sync stopped on {}", ctx.machine.name));
}

/// Old snapshots beyond KEEP_SNAPSHOTS that are behind this PC's base move to `_to_delete`.
fn prune(ctx: &Ctx, sync_id: &str, local: &Local) {
    let mut l = local.clone();
    let Ok(sc) = scan(ctx, sync_id, &mut l) else {
        return;
    };
    if sc.complete.len() <= KEEP_SNAPSHOTS || !sc.complete.contains_key(&local.base) {
        return;
    }
    let tips: HashSet<String> = tips(&sc.complete).into_iter().collect();
    let behind = ancestors(&sc.complete, &local.base);
    let mut all: Vec<&Manifest> = sc.complete.values().collect();
    all.sort_by(|a, b| created(b).cmp(&created(a)));
    for m in all.into_iter().skip(KEEP_SNAPSHOTS) {
        if tips.contains(&m.id) || m.id == local.base || !behind.contains(&m.id) {
            continue;
        }
        // Lands in `playthrough-sync\_to_delete\<id>-<time>` for the user to empty.
        let _ = crate::util::move_to_delete(&ctx.dir, &ctx.snaps(sync_id).join(&m.id));
    }
}

// ---------- lists ----------

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteView {
    pub sync_id: String,
    pub name: String,
    pub created_by: String,
    pub latest: Option<Manifest>,
    pub locked_by: Option<String>,
}

pub fn remote_players(ctx: &Ctx) -> Result<Vec<RemoteView>> {
    ctx.reachable()?;
    let mut out = vec![];
    for e in fs::read_dir(ctx.dir.join("players"))?.flatten() {
        let id = e.file_name().to_string_lossy().into_owned();
        let Ok(rp) = read_json::<RemotePlayer>(&e.path().join("player.json")) else {
            continue;
        };
        let mut scratch = Local::default();
        let sc = scan(ctx, &id, &mut scratch).ok();
        let latest = sc.and_then(|s| {
            let t = tips(&s.complete);
            t.first().and_then(|id| s.complete.get(id).cloned())
        });
        out.push(RemoteView {
            locked_by: other_lock(ctx, &id).map(|l| l.machine),
            sync_id: id,
            name: rp.name,
            created_by: rp.created_by,
            latest,
        });
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(out)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryItem {
    pub manifest: Manifest,
    pub this_pc: bool,
    pub is_base: bool,
    pub tip: bool,
}

pub fn history(ctx: &Ctx, pp: &PlayerPaths, sync_id: &str) -> Result<Vec<HistoryItem>> {
    ctx.reachable()?;
    let mut local = load_local(pp);
    let sc = scan(ctx, sync_id, &mut local)?;
    let tips: HashSet<String> = tips(&sc.complete).into_iter().collect();
    let mut v: Vec<HistoryItem> = sc
        .complete
        .values()
        .map(|m| HistoryItem {
            this_pc: m.machine_id == ctx.machine.id,
            is_base: m.id == local.base,
            tip: tips.contains(&m.id),
            manifest: m.clone(),
        })
        .collect();
    // Newest first; within the same second, a snapshot comes before its ancestors.
    let depth: BTreeMap<String, usize> = sc
        .complete
        .keys()
        .map(|k| (k.clone(), ancestors(&sc.complete, k).len()))
        .collect();
    v.sort_by(|a, b| {
        (created(&b.manifest), depth[&b.manifest.id])
            .cmp(&(created(&a.manifest), depth[&a.manifest.id]))
    });
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::saves::tests::make_slot;

    struct Pc {
        ctx: Ctx,
        pp: PlayerPaths,
    }

    fn pc(t: &Path, folder: &Path, name: &str) -> Pc {
        let root = t.join(name);
        let pp = PlayerPaths::new(&root.join("players"), "zac");
        fs::create_dir_all(pp.saves()).unwrap();
        Pc {
            ctx: Ctx {
                dir: folder.join("playthrough-sync"),
                machine: Machine {
                    id: format!("id-{name}"),
                    name: name.into(),
                },
                root,
                lock_wait: Duration::ZERO,
            },
            pp,
        }
    }

    const K: Keep = Keep {
        count: 60,
        pinned: &[],
    };

    fn play(p: &Pc, sync_id: &str, slot: &str, v: u64, title: &str, pct: f32) {
        let r = prepare(&p.ctx, &p.pp, sync_id, &K).unwrap();
        assert!(r.ready, "{:?}", r.status);
        check_prepared(&p.ctx, &p.pp, sync_id).unwrap();
        make_slot(&p.pp.saves(), slot, v, title, pct);
        let s = after_session(&p.ctx, &p.pp, sync_id, "test");
        assert_eq!(s, "Sync: saves sent.");
    }

    fn titles(p: &Pc) -> Vec<String> {
        slot_sums(&p.pp.saves())
            .unwrap()
            .into_iter()
            .map(|s| format!("{} {}", s.name, s.title.unwrap_or_default()))
            .collect()
    }

    #[test]
    fn two_pcs() {
        let t = tempfile::tempdir().unwrap();
        let folder = t.path().join("Dropbox");
        fs::create_dir_all(&folder).unwrap();
        let main = pc(t.path(), &folder, "Main");
        let lap = pc(t.path(), &folder, "Laptop");

        // Share from Main with one save; join on Laptop and pull it.
        make_slot(&main.pp.saves(), "SARC0001", 1, "Gear Up", 4.0);
        let id = share(&main.ctx, &main.pp, "Zac").unwrap();
        join(&lap.ctx, &lap.pp, &id).unwrap();
        assert_eq!(status(&lap.ctx, &lap.pp, &id, false).state, "newer");
        play(&lap, &id, "SARC0002", 1, "Moses", 30.0);
        assert_eq!(titles(&lap), vec!["SARC0001 Gear Up", "SARC0002 Moses"]);

        // Main fast-forwards to Laptop's saves; its own go to backups + archive first.
        assert_eq!(status(&main.ctx, &main.pp, &id, false).state, "newer");
        play(&main, &id, "SARC0003", 1, "Slam Dunk", 32.0);
        assert_eq!(titles(&main).len(), 3);

        // The lock: while Main holds it, Laptop is refused.
        let r = prepare(&main.ctx, &main.pp, &id, &K).unwrap();
        assert!(r.ready);
        let r = prepare(&lap.ctx, &lap.pp, &id, &K).unwrap();
        assert!(!r.ready);
        assert_eq!(r.status.state, "lockedOther");
        assert_eq!(r.status.lock_machine, "Main");
        assert!(check_prepared(&lap.ctx, &lap.pp, &id).is_err());

        // Main "crashes" holding the lock with a new save; it recovers on its next prepare.
        make_slot(&main.pp.saves(), "SARC0004", 1, "Coffee Break", 34.0);
        assert_eq!(
            status(&main.ctx, &main.pp, &id, false).state,
            "staleOwnLock"
        );
        let r = prepare(&main.ctx, &main.pp, &id, &K).unwrap();
        assert!(r.ready);
        assert!(r.notes[0].starts_with("Sent the saves"));
        after_session(&main.ctx, &main.pp, &id, "x");

        // Force unlock leads to a conflict: Main holds the lock, Laptop forces it and plays.
        play(&lap, &id, "SARC0005", 1, "Laptop only", 35.0); // Laptop pulls Main's first
        assert_eq!(titles(&lap).len(), 5);
        let r = prepare(&main.ctx, &main.pp, &id, &K).unwrap();
        assert!(r.ready);
        force_unlock(&lap.ctx, &id).unwrap();
        play(&lap, &id, "SARC0006", 1, "Afternoon Delight", 35.6);
        make_slot(&main.pp.saves(), "SARC0007", 1, "Main only", 34.6);
        after_session(&main.ctx, &main.pp, &id, "x");
        let s = status(&main.ctx, &main.pp, &id, false);
        assert_eq!(s.state, "conflict");
        assert_eq!(s.sides.len(), 2);
        let lap_side = s.sides.iter().find(|x| x.machine == "Laptop").unwrap();
        assert!(lap_side.suggested, "furthest save wins the suggestion");
        let r = prepare(&main.ctx, &main.pp, &id, &K).unwrap();
        assert_eq!(r.status.state, "conflict");
        assert!(
            !own_lock(&main.ctx, &id),
            "a refused prepare leaves no lock"
        );

        // Keep Laptop's side on Main; Main's own save stays in its archive.
        let msg = resolve(&main.ctx, &main.pp, &id, &lap_side.id, &K).unwrap();
        assert!(msg.contains("Laptop"));
        assert!(titles(&main).contains(&"SARC0006 Afternoon Delight".to_string()));
        assert!(!titles(&main).iter().any(|x| x.contains("Main only")));
        let lib = saves::library_entries(&main.pp.library());
        assert!(
            lib.iter()
                .any(|e| e.info.title.as_deref() == Some("Main only"))
        );
        assert_eq!(status(&main.ctx, &main.pp, &id, false).state, "inSync");
        // Laptop picks up the resolution: same saves, so it just adopts it.
        assert_eq!(status(&lap.ctx, &lap.pp, &id, false).state, "inSync");
        let h = history(&main.ctx, &main.pp, &id).unwrap();
        assert_eq!(h[0].manifest.kind, "resolve");
        assert_eq!(h[0].manifest.parents.len(), 2);
    }

    #[test]
    fn races_and_half_copies() {
        let t = tempfile::tempdir().unwrap();
        let folder = t.path().join("Drive");
        fs::create_dir_all(&folder).unwrap();
        let a = pc(t.path(), &folder, "A");
        let b = pc(t.path(), &folder, "B");
        make_slot(&a.pp.saves(), "SARC0001", 1, "One", 1.0);
        let id = share(&a.ctx, &a.pp, "Sam").unwrap();
        join(&b.ctx, &b.pp, &id).unwrap();

        // A cloud "conflicted copy" of the lock naming another PC blocks both PCs.
        let pd = a.ctx.player_dir(&id);
        write_json(
            &pd.join("lock (B's conflicted copy).json"),
            &LockInfo {
                version: 1,
                machine_id: "id-B".into(),
                machine: "B".into(),
                since: now_tz(),
            },
            false,
        )
        .unwrap();
        let r = prepare(&a.ctx, &a.pp, &id, &K).unwrap();
        assert_eq!(r.status.state, "lockedOther");
        release_lock(&b.ctx, &id);

        // A snapshot whose zip is still arriving is waited for, not used.
        play(&a, &id, "SARC0002", 1, "Two", 2.0);
        let h = history(&a.ctx, &a.pp, &id).unwrap();
        let zip = a.ctx.snaps(&id).join(&h[0].manifest.id).join("saves.zip");
        let full = fs::read(&zip).unwrap();
        fs::write(&zip, &full[..full.len() / 2]).unwrap();
        assert_eq!(status(&b.ctx, &b.pp, &id, false).state, "waiting");
        let r = prepare(&b.ctx, &b.pp, &id, &K).unwrap();
        assert_eq!(r.status.state, "waiting");
        fs::write(&zip, &full).unwrap();
        assert_eq!(status(&b.ctx, &b.pp, &id, false).state, "newer");

        // Folder gone at close: the snapshot waits and the lock stays; Sync now sends it.
        let r = prepare(&b.ctx, &b.pp, &id, &K).unwrap();
        assert!(r.ready);
        make_slot(&b.pp.saves(), "SARC0003", 1, "Three", 3.0);
        let moved = t.path().join("Drive-offline");
        fs::rename(&folder, &moved).unwrap();
        let s = after_session(&b.ctx, &b.pp, &id, "x");
        assert!(s.contains("can't be reached"), "{s}");
        assert_eq!(status(&b.ctx, &b.pp, &id, false).state, "unreachable");
        fs::rename(&moved, &folder).unwrap();
        assert_eq!(status(&a.ctx, &a.pp, &id, false).state, "lockedOther");
        let s = sync_now(&b.ctx, &b.pp, &id, &K).unwrap();
        assert!(s.contains("Cleared"), "{s}");
        assert_eq!(status(&a.ctx, &a.pp, &id, false).state, "newer");
        assert_eq!(status(&b.ctx, &b.pp, &id, false).state, "inSync");

        // A further session after all that still fast-forwards normally.
        play(&a, &id, "SARC0004", 1, "Four", 4.0);
        assert_eq!(titles(&a).len(), 4);
    }
}
