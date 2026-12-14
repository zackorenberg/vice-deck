//! Port of save-manager\saves.ps1: the larp/VODKA XGameSave layout, save headers, the library
//! (one folder per save, identified by the SHA-256 of blob 0) and zip backups.
//!
//! Layout: `saves\<user>\<scid>\<name>~<fnv1a64(name)>\v<N>\{0,1,manifest}`; the highest complete
//! `v<N>` is the slot's save. `manifest` = u32-LE length-prefixed UTF-8 strings: container name,
//! display name, blob names.
use crate::util::{now_iso, now_stamp, read_json, sha256_file, write_json};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn fnv1a64(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h = (h ^ *b as u64).wrapping_mul(0x100000001b3);
    }
    h
}

pub fn read_manifest(path: &Path) -> Option<Vec<String>> {
    let b = fs::read(path).ok()?;
    let mut out = vec![];
    let mut i = 0usize;
    while i + 4 <= b.len() {
        let n = u32::from_le_bytes(b[i..i + 4].try_into().ok()?) as usize;
        i += 4;
        if i + n > b.len() {
            return None;
        }
        out.push(String::from_utf8_lossy(&b[i..i + n]).into_owned());
        i += n;
    }
    if out.len() < 2 { None } else { Some(out) }
}

pub fn encode_manifest(strings: &[String]) -> Vec<u8> {
    let mut v = vec![];
    for s in strings {
        v.extend_from_slice(&(s.len() as u32).to_le_bytes());
        v.extend_from_slice(s.as_bytes());
    }
    v
}

#[derive(Clone, Debug)]
pub struct Version {
    pub dir: PathBuf,
    pub number: u64,
    pub name: String,
    pub display: String,
    pub blobs: Vec<String>,
}

fn version_number(name: &str) -> Option<u64> {
    let rest = name.strip_prefix('v')?;
    if rest.is_empty() || rest.starts_with('0') || !rest.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    rest.parse().ok()
}

/// The highest complete committed version of a container folder (as larp picks it).
pub fn current_version(container: &Path) -> Option<Version> {
    let mut versions: Vec<(u64, PathBuf)> = fs::read_dir(container)
        .ok()?
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| version_number(&e.file_name().to_string_lossy()).map(|n| (n, e.path())))
        .collect();
    versions.sort_by(|a, b| b.0.cmp(&a.0));
    for (n, dir) in versions {
        let Some(names) = read_manifest(&dir.join("manifest")) else {
            continue;
        };
        let blobs = names.len() - 2;
        if (0..blobs).all(|i| dir.join(i.to_string()).is_file()) {
            return Some(Version {
                dir,
                number: n,
                name: names[0].clone(),
                display: names[1].clone(),
                blobs: names[2..].to_vec(),
            });
        }
    }
    None
}

pub fn highest_version_number(container: &Path) -> u64 {
    let mut max = 0;
    if let Ok(rd) = fs::read_dir(container) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let base = name.strip_suffix(".new").unwrap_or(&name);
            if let Some(n) = version_number(base) {
                max = max.max(n);
            }
        }
    }
    max
}

/// What a save's data blob (file 0) says about itself: its 0x180-byte header is plain.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveInfo {
    pub title: String,
    pub mission: String,
    pub auto: bool,
    pub slot_name: String,
    pub slot_index: u32,
    pub percent: Option<f64>,
    /// Local time, ISO without zone.
    pub saved: Option<String>,
    pub bytes: u64,
}

pub fn parse_header(h: &[u8], len: u64) -> Option<SaveInfo> {
    if h.len() < 0x180 || &h[0..4] != b"ASAV" {
        return None;
    }
    let units: Vec<u16> = h[0x28..0x128]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    let title = String::from_utf16_lossy(&units[..end]);
    let slot_raw = &h[0x128..0x148];
    let slot_end = slot_raw
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(slot_raw.len());
    let slot_name = String::from_utf8_lossy(&slot_raw[..slot_end]).into_owned();
    let pct = f32::from_le_bytes(h[0x158..0x15c].try_into().ok()?);
    let percent = if pct.is_nan() || !(0.0..=100.0).contains(&pct) {
        None
    } else {
        Some(pct as f64)
    };
    let secs = i64::from_le_bytes(h[0x20..0x28].try_into().ok()?);
    let saved = if secs > 0 && secs < 4102444800 {
        chrono::DateTime::from_timestamp(secs, 0).map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%dT%H:%M:%S")
                .to_string()
        })
    } else {
        None
    };
    let mission = strip_prefix_tag(&title);
    let auto = title.starts_with("(Autosave)");
    Some(SaveInfo {
        title,
        mission,
        auto,
        slot_name,
        slot_index: u32::from_le_bytes(h[0x15c..0x160].try_into().ok()?),
        percent,
        saved,
        bytes: len,
    })
}

fn strip_prefix_tag(title: &str) -> String {
    for tag in ["(Autosave)", "(Quicksave)", "(Checkpoint)"] {
        if let Some(rest) = title.strip_prefix(tag) {
            return rest.trim_start().to_string();
        }
    }
    title.to_string()
}

pub fn read_save_info(blob0: &Path) -> Option<SaveInfo> {
    use std::io::Read;
    let mut f = fs::File::open(blob0).ok()?;
    let len = f.metadata().ok()?.len();
    let mut h = vec![0u8; 0x180];
    let mut got = 0;
    while got < h.len() {
        match f.read(&mut h[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(_) => return None,
        }
    }
    if got < 0x180 {
        return None;
    }
    parse_header(&h, len)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Slot {
    pub name: String,
    pub slot: u32,
    pub container_dir: String,
    pub version: u64,
    pub info: Option<SaveInfo>,
    pub hash: String,
    #[serde(skip)]
    pub ver: Option<Version>,
}

fn is_sarc_container(name: &str) -> bool {
    // ^SARC\d{4}~[0-9a-f]{16}$
    let b = name.as_bytes();
    b.len() == 4 + 4 + 1 + 16
        && name.starts_with("SARC")
        && b[4..8].iter().all(u8::is_ascii_digit)
        && b[8] == b'~'
        && b[9..]
            .iter()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(c))
}

/// Folders up to three levels under `saves` (saves\<user>\<scid>\<container>).
fn containers(saves: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    let mut level = vec![saves.to_path_buf()];
    for _ in 0..3 {
        let mut next = vec![];
        for d in &level {
            if let Ok(rd) = fs::read_dir(d) {
                for e in rd.flatten() {
                    if e.path().is_dir() {
                        out.push(e.path());
                        next.push(e.path());
                    }
                }
            }
        }
        level = next;
    }
    out
}

pub fn slots(saves: &Path) -> Result<Vec<Slot>> {
    if !saves.exists() {
        return Ok(vec![]);
    }
    let mut out = vec![];
    for c in containers(saves) {
        let name = c.file_name().unwrap().to_string_lossy().into_owned();
        if !is_sarc_container(&name) {
            continue;
        }
        let Some(v) = current_version(&c) else {
            continue;
        };
        let blob0 = v.dir.join("0");
        let info = read_save_info(&blob0);
        let hash = sha256_file(&blob0)?;
        out.push(Slot {
            slot: v.name.get(4..).and_then(|s| s.parse().ok()).unwrap_or(0),
            name: v.name.clone(),
            container_dir: c.display().to_string(),
            version: v.number,
            info,
            hash,
            ver: Some(v),
        });
    }
    out.sort_by_key(|s| s.slot);
    Ok(out)
}

/// The folder that holds the containers (`saves\<user>\<scid>`).
pub fn provider(saves: &Path) -> Result<PathBuf> {
    let all = containers(saves);
    for pat in ["SARC", "Player~"] {
        if let Some(c) = all
            .iter()
            .find(|c| c.file_name().unwrap().to_string_lossy().starts_with(pat))
        {
            return Ok(c.parent().unwrap().to_path_buf());
        }
    }
    bail!(tr!(
        "saves.no_save_provider_folder_under_start",
        a0 = saves.display()
    ))
}

/// `info.json`: the keys saves.ps1 writes, plus the launcher's own (ignored by the script).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EntryInfo {
    pub slot: String,
    pub title: Option<String>,
    pub mission: Option<String>,
    pub autosave: Option<bool>,
    pub percent: Option<f64>,
    pub saved: String,
    pub archived: String,
    pub hash: String,
    pub blobs: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

impl EntryInfo {
    pub fn blob_names(&self) -> Vec<String> {
        match &self.blobs {
            serde_json::Value::Array(a) => a
                .iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect(),
            serde_json::Value::String(s) => vec![s.clone()],
            _ => vec![],
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub dir: String,
    pub info: EntryInfo,
}

pub fn library_entries(library: &Path) -> Vec<Entry> {
    let mut out = vec![];
    if let Ok(rd) = fs::read_dir(library) {
        for e in rd.flatten() {
            let p = e.path();
            let j = p.join("info.json");
            let name = e.file_name().to_string_lossy().into_owned();
            // `.x.copying` and `x.partial` are entries still being written.
            if !p.is_dir() || !j.exists() || name.starts_with('.') || name.ends_with(".partial") {
                continue;
            }
            // info.json has no version key; read_json only checks one when present.
            if let Ok(info) = read_json::<EntryInfo>(&j) {
                out.push(Entry {
                    id: e.file_name().to_string_lossy().into_owned(),
                    dir: p.display().to_string(),
                    info,
                });
            }
        }
    }
    out.sort_by(|a, b| b.info.saved.cmp(&a.info.saved));
    out
}

/// Copy every slot's current save into the library when its blob-0 hash is new. Returns the new entries.
/// Copy every entry of `library` whose save isn't in `dest` yet (by hash) into `dest`, under the
/// same folder name, so the save manager (saves.ps1) lists it. Nothing in `dest` is changed.
pub fn mirror(library: &Path, dest: &Path) -> Result<usize> {
    mirror_where(library, dest, |_| true)
}

/// Every file an entry lists is there and its data matches its hash: a copy from another PC
/// through a cloud folder can show up a file at a time.
pub fn entry_complete(e: &Entry) -> bool {
    let dir = Path::new(&e.dir);
    let blobs = e.info.blobs.as_array().map_or(1, |a| a.len().max(1));
    dir.join("manifest").is_file()
        && (0..blobs).all(|i| dir.join(i.to_string()).is_file())
        && sha256_file(&dir.join("0")).is_ok_and(|h| h.eq_ignore_ascii_case(&e.info.hash))
}

/// `mirror`, taking only the entries `take` accepts.
pub fn mirror_where(library: &Path, dest: &Path, take: impl Fn(&Entry) -> bool) -> Result<usize> {
    fs::create_dir_all(dest)?;
    let known: std::collections::HashSet<String> = library_entries(dest)
        .into_iter()
        .map(|e| e.info.hash.to_lowercase())
        .collect();
    let mut n = 0;
    for e in library_entries(library) {
        let to = dest.join(&e.id);
        if known.contains(&e.info.hash.to_lowercase()) || to.exists() || !take(&e) {
            continue;
        }
        let tmp = dest.join(format!(".{}.copying", e.id));
        if tmp.exists() {
            fs::remove_dir_all(&tmp)?; // our own half-copy from an interrupted run
        }
        crate::util::copy_tree(Path::new(&e.dir), &tmp)?;
        fs::rename(&tmp, &to)?;
        n += 1;
    }
    Ok(n)
}

pub fn archive(saves: &Path, library: &Path, install: Option<&str>) -> Result<Vec<Entry>> {
    fs::create_dir_all(library)?;
    let mut known: std::collections::HashSet<String> = library_entries(library)
        .into_iter()
        .map(|e| e.info.hash.to_lowercase())
        .collect();
    let mut added = vec![];
    for s in slots(saves)? {
        if known.contains(&s.hash) {
            continue;
        }
        let v = s.ver.as_ref().unwrap();
        let saved = s
            .info
            .as_ref()
            .and_then(|i| i.saved.clone())
            .unwrap_or_else(now_iso);
        let stamp = saved.replace(['-', ':'], "").replace('T', "-");
        let id = format!("{}_{}_{}", stamp, s.name, &s.hash[..10]);
        let dest = library.join(&id);
        if dest.exists() {
            continue; // never change an existing entry
        }
        let staged = library.join(format!("{id}.partial"));
        let _ = fs::remove_dir_all(&staged);
        fs::create_dir_all(&staged)?;
        for i in 0..v.blobs.len() {
            fs::copy(v.dir.join(i.to_string()), staged.join(i.to_string()))?;
        }
        fs::copy(v.dir.join("manifest"), staged.join("manifest"))?;
        let info = s.info.clone().unwrap_or_default();
        let entry = EntryInfo {
            slot: s.name.clone(),
            title: Some(info.title.clone()),
            mission: Some(info.mission.clone()),
            autosave: Some(info.auto),
            percent: info.percent,
            saved,
            archived: now_iso(),
            hash: s.hash.clone(),
            blobs: serde_json::json!(v.blobs),
            display: Some(v.display.clone()),
            install: install.map(String::from),
            source: None,
        };
        write_json(&staged.join("info.json"), &entry, false)?;
        fs::rename(&staged, &dest)?;
        known.insert(s.hash.clone());
        added.push(Entry {
            id,
            dir: dest.display().to_string(),
            info: entry,
        });
    }
    Ok(added)
}

/// Zip the saves folder into `backups\saves-<time>.zip`; keep the newest `keep` plus pinned ones.
pub fn backup(
    saves: &Path,
    backups: &Path,
    keep: usize,
    pinned: &[String],
) -> Result<Option<PathBuf>> {
    if !saves.exists() {
        return Ok(None);
    }
    fs::create_dir_all(backups)?;
    let zip_path = backups.join(format!("saves-{}.zip", now_stamp()));
    zip_saves(saves, &zip_path)?;
    prune_backups(backups, keep, pinned)?;
    Ok(Some(zip_path))
}

/// Zip a saves folder (entries under `saves/`) through a `.partial` file and a rename.
pub fn zip_saves(saves: &Path, zip_path: &Path) -> Result<()> {
    let tmp = crate::util::with_suffix(zip_path, ".partial");
    {
        let f = fs::File::create(&tmp)?;
        let mut z = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        add_dir(&mut z, saves, "saves", opts)?;
        z.finish()?;
    }
    fs::rename(&tmp, zip_path)?;
    Ok(())
}

pub fn add_dir<W: Write + std::io::Seek>(
    z: &mut zip::ZipWriter<W>,
    dir: &Path,
    prefix: &str,
    opts: zip::write::SimpleFileOptions,
) -> Result<()> {
    z.add_directory(format!("{prefix}/"), opts)?;
    let mut entries: Vec<_> = fs::read_dir(dir)
        .with_context(|| tr!("io.reading", path = dir.display()))?
        .flatten()
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        let name = format!("{prefix}/{}", e.file_name().to_string_lossy());
        if p.is_dir() {
            add_dir(z, &p, &name, opts)?;
        } else {
            z.start_file(name, opts)?;
            let mut f = fs::File::open(&p)?;
            std::io::copy(&mut f, z)?;
        }
    }
    Ok(())
}

/// Old backups beyond `keep` go to the launcher's `_to_delete` bin next to the backups folder's player.
fn prune_backups(backups: &Path, keep: usize, pinned: &[String]) -> Result<()> {
    let mut zips: Vec<String> = fs::read_dir(backups)?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("saves-") && n.ends_with(".zip"))
        .collect();
    zips.sort_by(|a, b| b.cmp(a));
    let old: Vec<_> = zips
        .into_iter()
        .filter(|n| !pinned.contains(n))
        .skip(keep)
        .collect();
    if old.is_empty() {
        return Ok(());
    }
    let bin = backups.join("_pruned");
    fs::create_dir_all(&bin)?;
    for n in old {
        fs::rename(backups.join(&n), bin.join(&n))?;
    }
    Ok(())
}

pub fn list_backups(backups: &Path) -> Vec<(String, u64)> {
    let mut v: Vec<(String, u64)> = fs::read_dir(backups)
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    let n = e.file_name().to_string_lossy().into_owned();
                    n.starts_with("saves-") && n.ends_with(".zip")
                })
                .map(|e| {
                    (
                        e.file_name().to_string_lossy().into_owned(),
                        e.metadata().map(|m| m.len()).unwrap_or(0),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v
}

/// Put a library entry into a slot as a new version. `to_slot` = another slot (rewrites the header's
/// slot name at 0x128 and index at 0x15c, as saves.ps1's experimental restore does).
/// The caller archives and backs up first.
pub fn restore(saves: &Path, entry: &Entry, to_slot: Option<u32>) -> Result<String> {
    let mut target = entry.info.slot.clone();
    let mut cross = false;
    if let Some(k) = to_slot {
        target = format!("SARC{k:04}");
        cross = target != entry.info.slot;
    }
    let prov = provider(saves)?;
    let existing = slots(saves)?.into_iter().find(|s| s.name == target);
    let cdir = match existing {
        Some(s) => PathBuf::from(s.container_dir),
        None => prov.join(format!("{target}~{:016x}", fnv1a64(&target))),
    };
    fs::create_dir_all(&cdir)?;
    let n = highest_version_number(&cdir) + 1;
    let staged = cdir.join(format!("v{n}.new"));
    if staged.exists() {
        bail!(tr!("saves.a_half_written_is_in_the", a0 = staged.display()));
    }
    fs::create_dir_all(&staged)?;
    let src = PathBuf::from(&entry.dir);
    let blobs = entry.info.blob_names();
    for i in 0..blobs.len() {
        fs::copy(src.join(i.to_string()), staged.join(i.to_string()))?;
    }
    if cross {
        let p = staged.join("0");
        let mut b = fs::read(&p)?;
        if b.len() < 0x180 {
            bail!(tr!("saves.blob_0_is_too_short_to"));
        }
        b[0x128..0x148].fill(0);
        b[0x128..0x128 + target.len()].copy_from_slice(target.as_bytes());
        b[0x15c..0x160].copy_from_slice(&to_slot.unwrap().to_le_bytes());
        fs::write(&p, b)?;
        let mut strings = vec![target.clone(), target.clone()];
        strings.extend(blobs);
        fs::write(staged.join("manifest"), encode_manifest(&strings))?;
    } else {
        fs::copy(src.join("manifest"), staged.join("manifest"))?;
    }
    fs::rename(&staged, cdir.join(format!("v{n}")))?;
    Ok(format!("{target} v{n}"))
}

/// Restore a whole backup zip into `saves` (which the caller has moved aside first).
pub fn extract_backup(zip_path: &Path, saves: &Path) -> Result<()> {
    let f = fs::File::open(zip_path)?;
    let mut z = zip::ZipArchive::new(f)?;
    for i in 0..z.len() {
        let mut e = z.by_index(i)?;
        let Some(rel) = e.enclosed_name() else {
            continue;
        };
        let rel = rel.strip_prefix("saves").unwrap_or(&rel).to_path_buf();
        let out = saves.join(rel);
        if e.is_dir() {
            fs::create_dir_all(&out)?;
        } else {
            if let Some(d) = out.parent() {
                fs::create_dir_all(d)?;
            }
            let mut f = fs::File::create(&out)?;
            std::io::copy(&mut e, &mut f)?;
        }
    }
    Ok(())
}

/// Copy save-manager library entries in (same folder names and hashes); skips hashes already present.
pub fn import_library(from: &Path, library: &Path) -> Result<usize> {
    fs::create_dir_all(library)?;
    let known: std::collections::HashSet<String> = library_entries(library)
        .into_iter()
        .map(|e| e.info.hash.to_lowercase())
        .collect();
    let mut n = 0;
    for e in library_entries(from) {
        if known.contains(&e.info.hash.to_lowercase()) {
            continue;
        }
        let dest = library.join(&e.id);
        if dest.exists() {
            continue;
        }
        crate::util::copy_tree(Path::new(&e.dir), &dest)?;
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn header(title: &str, slot: &str, pct: f32, secs: i64) -> Vec<u8> {
        let mut h = vec![0u8; 0x200];
        h[0..4].copy_from_slice(b"ASAV");
        h[0x20..0x28].copy_from_slice(&secs.to_le_bytes());
        for (i, u) in title.encode_utf16().enumerate() {
            h[0x28 + 2 * i..0x2a + 2 * i].copy_from_slice(&u.to_le_bytes());
        }
        h[0x128..0x128 + slot.len()].copy_from_slice(slot.as_bytes());
        h[0x158..0x15c].copy_from_slice(&pct.to_le_bytes());
        h[0x15c..0x160].copy_from_slice(&slot[4..].parse::<u32>().unwrap().to_le_bytes());
        h
    }

    pub(crate) fn make_slot(saves: &Path, name: &str, n: u64, title: &str, pct: f32) {
        let c = saves
            .join("0009000000000001")
            .join("00000000-0000-0000-0000-00007952987a")
            .join(format!("{name}~{:016x}", fnv1a64(name)));
        let v = c.join(format!("v{n}"));
        fs::create_dir_all(&v).unwrap();
        fs::write(v.join("0"), header(title, name, pct, 1_765_000_000)).unwrap();
        fs::write(v.join("1"), b"hdr").unwrap();
        let m = encode_manifest(&[
            name.into(),
            name.into(),
            "Save Game Data".into(),
            "Save Game Header".into(),
        ]);
        fs::write(v.join("manifest"), m).unwrap();
    }

    #[test]
    fn header_and_fnv() {
        assert_eq!(fnv1a64(""), 0xcbf29ce484222325);
        let i = parse_header(
            &header("(Autosave) Don Gone", "SARC0015", 19.8, 1_765_000_000),
            512,
        )
        .unwrap();
        assert_eq!(i.title, "(Autosave) Don Gone");
        assert_eq!(i.mission, "Don Gone");
        assert!(i.auto);
        assert_eq!(i.slot_name, "SARC0015");
        assert_eq!(i.slot_index, 15);
        assert!((i.percent.unwrap() - 19.8).abs() < 1e-4);
        assert!(i.saved.is_some());
        assert!(
            parse_header(&header("x", "SARC0001", f32::NAN, 0), 512)
                .unwrap()
                .percent
                .is_none()
        );
    }

    #[test]
    fn mirror_copies_new_saves_once() {
        let t = tempfile::tempdir().unwrap();
        let a = t.path().join("a");
        make_slot(&a, "SARC0001", 1, "One", 1.0);
        make_slot(&a, "SARC0002", 1, "Two", 2.0);
        let lib = t.path().join("lib");
        archive(&a, &lib, None).unwrap();
        let sm = t.path().join("sm");
        // The save manager already has one of them, under another folder name.
        let first = library_entries(&lib).remove(0);
        crate::util::copy_tree(Path::new(&first.dir), &sm.join("older-name")).unwrap();
        assert_eq!(mirror(&lib, &sm).unwrap(), 1);
        assert_eq!(library_entries(&sm).len(), 2);
        assert_eq!(mirror(&lib, &sm).unwrap(), 0);
    }

    #[test]
    fn archive_backup_restore() {
        let t = tempfile::tempdir().unwrap();
        let saves = t.path().join("saves");
        let lib = t.path().join("library");
        make_slot(&saves, "SARC0001", 1, "Gear Up", 4.95);
        make_slot(&saves, "SARC0015", 2, "(Autosave) Gear Up", 4.95);
        // An incomplete newer version must be ignored.
        let c = saves
            .join("0009000000000001")
            .join("00000000-0000-0000-0000-00007952987a")
            .join(format!("SARC0001~{:016x}", fnv1a64("SARC0001")));
        fs::create_dir_all(c.join("v3")).unwrap();
        let s = slots(&saves).unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].version, 1);
        let added = archive(&saves, &lib, Some("test")).unwrap();
        assert_eq!(added.len(), 2);
        assert_eq!(
            archive(&saves, &lib, None).unwrap().len(),
            0,
            "dedupe by hash"
        );
        let zip = backup(&saves, &t.path().join("backups"), 60, &[])
            .unwrap()
            .unwrap();
        assert!(zip.exists());
        let entry = library_entries(&lib)
            .into_iter()
            .find(|e| e.info.slot == "SARC0001")
            .unwrap();
        let r = restore(&saves, &entry, Some(3)).unwrap();
        assert_eq!(r, "SARC0003 v1");
        let s = slots(&saves).unwrap();
        let s3 = s.iter().find(|s| s.name == "SARC0003").unwrap();
        assert_eq!(s3.info.as_ref().unwrap().slot_index, 3);
        assert_eq!(s3.info.as_ref().unwrap().slot_name, "SARC0003");
        let r = restore(&saves, &entry, None).unwrap();
        assert_eq!(r, "SARC0001 v4", "goes above the incomplete v3");
        let out = t.path().join("restored");
        extract_backup(&zip, &out).unwrap();
        assert_eq!(slots(&out).unwrap().len(), 2);
    }

    /// Parity with saves.ps1 on the real library under VD_REAL_DIR (skipped when it isn't set).
    #[test]
    fn real_library_parity() {
        let Some(base) = std::env::var_os("VD_REAL_DIR") else {
            return;
        };
        let lib = &Path::new(&base).join("save-manager").join("library");
        if !lib.exists() {
            return;
        }
        let entries = library_entries(lib);
        assert!(!entries.is_empty());
        let ch: crate::chapters::Chapters =
            serde_json::from_str(include_str!("../defaults/chapters.json")).unwrap();
        let places = ch.place_all(
            &entries
                .iter()
                .map(|e| (e.info.mission.clone().unwrap_or_default(), e.info.percent))
                .collect::<Vec<_>>(),
        );
        for (e, p) in entries.iter().zip(places) {
            let blob0 = Path::new(&e.dir).join("0");
            let info = read_save_info(&blob0).expect("header");
            assert_eq!(Some(info.title.clone()), e.info.title, "{}", e.id);
            assert_eq!(info.auto, e.info.autosave.unwrap());
            assert_eq!(sha256_file(&blob0).unwrap(), e.info.hash.to_lowercase());
            if let (Some(a), Some(b)) = (info.percent, e.info.percent) {
                assert!((a - b).abs() < 1e-3);
            }
            eprintln!(
                "{:<10} {:>6.2}% {:<28} {}",
                e.info.slot,
                info.percent.unwrap_or(-1.0),
                info.title,
                p.group
            );
        }
    }

    #[test]
    fn real_settings_schema() {
        let Some(base) = std::env::var_os("VD_REAL_DIR") else {
            return;
        };
        let p = &Path::new(&base).join(r"vodka-v0.6.0-data\7952987A\settings.ini");
        if !p.exists() {
            return;
        }
        let (sections, keys) = crate::ini::parse_schema(&crate::util::read_text(p).unwrap());
        assert_eq!(sections, vec!["picture", "untested"]);
        let fr = keys.iter().find(|k| k.key == "frame_generation").unwrap();
        assert_eq!(fr.label, "Frame generation");
        assert_eq!(fr.env.as_deref(), Some("LARP_FRAME_GENERATION"));
        assert!(fr.values.contains(&"4x".to_string()));
        eprintln!(
            "{} keys; {} without a value list",
            keys.len(),
            keys.iter().filter(|k| k.values.is_empty()).count()
        );
    }
}
