//! Shared libraries: DLSS, Streamline, FSR and the rest kept once, for every layer that wants
//! them, in `<libraries folder>\<library>\<version>\`.
//!
//! - Only a file whose SHA-256 is in `runtimes.json` is used or put there. `library.json` keeps
//!   each file's size and date, so a file is hashed again only when one of those changed.
//! - A layer is told where a library is by a variable. What has to be in the layer's own folder
//!   (`place` in its type file) is a hard link to the shared file, or a copy where Windows can't
//!   link (another drive). Never a junction or symlink: VODKA refuses the DLSS 5 model through one.
//! - `placed-files.json` lists what was put in the layers' folders. A different file that isn't in
//!   it is somebody's own, and stays until the person asks for it to be replaced.
//! - A library that is missing or damaged is not used: the layer's own files are, as before.
use crate::AppState;
use crate::kinds::{Kind, Kinds, Library};
use crate::setup::{Component, component_dir, runtimes};
use crate::store::{Config, Install, Root};
use crate::util::{move_to_delete, now_iso, read_json, sha256_file, with_suffix, write_json};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Component as Part, Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::State as Managed;

pub const SHARED: &str = "shared";

/// One reader or writer of the two lists at a time.
static LISTS: Mutex<()> = Mutex::new(());

// ---------------------------------------------------------------------------------------------
// What there can be

/// One library at one version, with the parts it is made of.
pub struct Lib {
    pub id: String,
    pub version: String,
    pub parts: Vec<Component>,
}

pub fn catalog() -> Vec<Lib> {
    let mut out: Vec<Lib> = vec![];
    #[cfg(test)]
    let runtimes = || tests::RUNTIMES.with(|r| r.borrow().clone()).unwrap_or_else(runtimes);
    for c in runtimes().components.into_iter().filter(|c| !c.library.is_empty()) {
        match out.iter_mut().find(|l| l.id == c.library && l.version == c.version) {
            Some(l) => l.parts.push(c),
            None => out.push(Lib { id: c.library.clone(), version: c.version.clone(), parts: vec![c] }),
        }
    }
    out
}

impl Lib {
    pub(crate) fn dir(&self, base: &Path) -> PathBuf {
        base.join(&self.id).join(&self.version)
    }

    pub(crate) fn label(&self) -> &str {
        self.parts.iter().find(|p| !p.extra).map_or(&self.id, |p| &p.label)
    }

    /// (part, file name, SHA-256) of every file a layer loads.
    pub(crate) fn files(&self) -> impl Iterator<Item = (&Component, &str, &str)> {
        self.parts.iter().flat_map(|p| {
            p.files
                .iter()
                .filter(|f| p.check.contains(&f.name))
                .map(move |f| (p, f.name.as_str(), f.sha256.as_str()))
        })
    }

    /// The first file of the library: what a variable that names a file gets.
    fn first_file(&self) -> &str {
        self.files().next().map_or("", |(_, n, _)| n)
    }
}

/// The folder in use, and the one used when none is set.
pub fn default_dir(root: &Root) -> PathBuf {
    root.root.join("libraries")
}

pub fn dir(root: &Root, cfg: &Config) -> PathBuf {
    if cfg.libraries_dir.trim().is_empty() {
        default_dir(root)
    } else {
        root.resolve(&cfg.libraries_dir)
    }
}

// ---------------------------------------------------------------------------------------------
// The state of what is there

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Ready,
    Missing,
    /// Some of its files are there.
    Partial,
    /// A file isn't the one it should be.
    Damaged,
    /// A file changed (or is new) and wasn't hashed yet.
    Unchecked,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Seen {
    sha256: String,
    size: u64,
    /// 100 ns since 1970.
    modified: u64,
    added: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Index {
    version: u32,
    files: BTreeMap<String, Seen>,
}

fn index_path(base: &Path) -> PathBuf {
    base.join("library.json")
}

/// A list that can't be read is started again: every file is hashed once more.
fn read_index(base: &Path) -> Index {
    read_json(&index_path(base)).unwrap_or_default()
}

fn write_index(base: &Path, mut ix: Index) -> Result<()> {
    ix.version = 1;
    write_json(&index_path(base), &ix, false)
}

fn stamp(p: &Path) -> Option<(u64, u64)> {
    let m = fs::metadata(p).ok().filter(|m| m.is_file())?;
    let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some((m.len(), (t.as_nanos() / 100) as u64))
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Look {
    /// Sizes and dates only.
    Quick,
    /// Hashes what changed since it was last hashed.
    Changed,
    /// Hashes everything.
    All,
}

pub(crate) struct FileState {
    part: String,
    extra: bool,
    pub(crate) name: String,
    pub(crate) state: State,
    bytes: u64,
}

fn look(base: &Path, lib: &Lib, ix: &mut Index, how: Look) -> (State, Vec<FileState>) {
    let dir = lib.dir(base);
    let mut files = vec![];
    for (part, name, want) in lib.files() {
        let p = dir.join(name);
        let key = format!("{}/{}/{name}", lib.id, lib.version);
        let now = stamp(&p);
        let state = match now {
            None => {
                ix.files.remove(&key);
                State::Missing
            }
            Some((size, modified)) => {
                let known = ix.files.get(&key).filter(|s| how != Look::All && s.size == size && s.modified == modified);
                match known {
                    Some(s) if s.sha256.eq_ignore_ascii_case(want) => State::Ready,
                    Some(_) => State::Damaged,
                    None if how == Look::Quick => State::Unchecked,
                    None => {
                        let sha256 = sha256_file(&p).unwrap_or_default();
                        let same = sha256.eq_ignore_ascii_case(want);
                        ix.files.insert(key, Seen { sha256, size, modified, added: now_iso() });
                        if same { State::Ready } else { State::Damaged }
                    }
                }
            }
        };
        files.push(FileState {
            part: part.id.clone(),
            extra: part.extra,
            name: name.into(),
            state,
            bytes: now.map_or(0, |n| n.0),
        });
    }
    // A wrong file counts against the library even in a part it can do without: the layer would
    // load it from there (a wrong DLSS 5 model turns the feature off).
    let any = |s: State| files.iter().any(|f| f.state == s);
    let main: Vec<State> = files.iter().filter(|f| !f.extra).map(|f| f.state).collect();
    let state = if any(State::Damaged) {
        State::Damaged
    } else if main.iter().all(|s| *s == State::Missing) {
        State::Missing
    } else if main.contains(&State::Missing) {
        State::Partial
    } else if any(State::Unchecked) {
        State::Unchecked
    } else {
        State::Ready
    };
    (state, files)
}

pub(crate) fn looked(base: &Path, lib: &Lib, how: Look) -> (State, Vec<FileState>) {
    let _g = LISTS.lock().unwrap_or_else(|p| p.into_inner());
    let mut ix = read_index(base);
    let before = serde_json::to_string(&ix).unwrap_or_default();
    let r = look(base, lib, &mut ix, how);
    if how != Look::Quick && serde_json::to_string(&ix).unwrap_or_default() != before {
        let _ = write_index(base, ix);
    }
    r
}

// ---------------------------------------------------------------------------------------------
// Putting files where a layer needs them

/// The file's own number on its drive (two names of one file have the same), and how many names
/// it has.
#[cfg(windows)]
pub(crate) fn file_names(p: &Path) -> Option<(String, u32)> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
    let f = fs::File::open(p).ok()?;
    let mut i = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(f.as_raw_handle()), &mut i) }.ok()?;
    Some((format!("{:x}-{:x}{:08x}", i.dwVolumeSerialNumber, i.nFileIndexHigh, i.nFileIndexLow), i.nNumberOfLinks))
}
#[cfg(not(windows))]
pub(crate) fn file_names(_: &Path) -> Option<(String, u32)> {
    None
}
fn file_id(p: &Path) -> Option<String> {
    file_names(p).map(|n| n.0)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct PlacedFile {
    library: String,
    sha256: String,
    /// A hard link to the shared file (else a copy).
    linked: bool,
    file_id: String,
    time: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Placed {
    version: u32,
    files: BTreeMap<String, PlacedFile>,
}

fn placed_path(root: &Root) -> PathBuf {
    root.root.join("placed-files.json")
}

pub(crate) fn key(p: &Path) -> String {
    p.display().to_string().replace('/', "\\").to_lowercase()
}

/// The list of placed files. In a portable folder what is inside it is written from there
/// (`.\\layers\\...`), so the list is still right once the folder is moved.
fn read_placed(root: &Root) -> Placed {
    let mut l: Placed = read_json(&placed_path(root)).unwrap_or_default();
    let at = key(&root.root);
    l.files = l.files.into_iter().map(|(k, v)| (k.strip_prefix('.').map_or(k.clone(), |r| format!("{at}{r}")), v)).collect();
    l
}

fn write_placed(root: &Root, l: Placed) -> Result<()> {
    let at = key(&root.root);
    let inside = |k: &str| k.strip_prefix(&at).filter(|r| root.portable && r.starts_with('\\')).map(|r| format!(".{r}"));
    let files = l.files.into_iter().map(|(k, v)| (inside(&k).unwrap_or(k), v)).collect();
    write_json(&placed_path(root), &Placed { version: 1, files }, false)
}

/// Runs `f` with the list of placed files, and saves it when it changed.
fn with_placed<T>(root: &Root, f: impl FnOnce(&mut Placed) -> T) -> T {
    let _g = LISTS.lock().unwrap_or_else(|p| p.into_inner());
    let mut l = read_placed(root);
    let before = serde_json::to_string(&l.files).unwrap_or_default();
    let r = f(&mut l);
    if serde_json::to_string(&l.files).unwrap_or_default() != before {
        if let Err(x) = write_placed(root, l) {
            crate::log(root, &format!("placed-files.json: {x:#}"));
        }
    }
    r
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Put {
    Linked,
    Copied,
    /// The layer had the same file already: its own.
    Own,
    /// A different file is there that Vice Deck didn't put there.
    Blocked,
    /// Not there yet (it is put there when the layer starts).
    Waiting,
}

/// What `target` is now, seen from the shared file `src`.
fn put_state(l: &Placed, src: &Path, sha: &str, target: &Path) -> Put {
    if !target.exists() {
        return Put::Waiting;
    }
    let id = file_id(target);
    if id.is_some() && id == file_id(src) {
        return Put::Linked;
    }
    let have = || sha256_file(target).unwrap_or_default();
    match l.files.get(&key(target)) {
        // A link to a shared file that has been replaced since.
        Some(r) if r.linked && Some(&r.file_id) == id.as_ref() => Put::Waiting,
        // A link becomes a copy when its folder is moved to another drive.
        Some(r) => match have() {
            h if h.eq_ignore_ascii_case(sha) => Put::Copied,
            // The shared version changed; the copy is still the one that was made.
            h if h.eq_ignore_ascii_case(&r.sha256) => Put::Waiting,
            _ => Put::Blocked,
        },
        _ if have().eq_ignore_ascii_case(sha) => Put::Own,
        _ => Put::Blocked,
    }
}

/// Links (else copies) `src` to `target`, over a file of Vice Deck's own if there is one.
fn put(l: &mut Placed, library: &str, src: &Path, sha: &str, target: &Path) -> Result<Put> {
    let now = put_state(l, src, sha, target);
    if now != Put::Waiting {
        return Ok(now);
    }
    if let Some(d) = target.parent() {
        fs::create_dir_all(d).with_context(|| tr!("io.creating", path = d.display()))?;
    }
    let tmp = with_suffix(target, ".vd-new");
    let _ = fs::remove_file(&tmp);
    let linked = fs::hard_link(src, &tmp).is_ok();
    if !linked {
        copy_checked(src, &tmp, sha)?;
    }
    if let Err(x) = fs::rename(&tmp, target) {
        let _ = fs::remove_file(&tmp);
        return Err(x).with_context(|| tr!("io.replacing", path = target.display()));
    }
    l.note(library, sha, target, linked);
    Ok(if linked { Put::Linked } else { Put::Copied })
}

impl Placed {
    fn note(&mut self, library: &str, sha: &str, target: &Path, linked: bool) {
        self.files.insert(
            key(target),
            PlacedFile {
                library: library.into(),
                sha256: sha.to_lowercase(),
                linked,
                file_id: file_id(target).unwrap_or_default(),
                time: now_iso(),
            },
        );
    }
}

/// Puts a link to `src` where `target` is, once `away` has taken that file out. The link is made
/// first: where Windows can't make one, the file stays.
pub(crate) fn link_over(root: &Root, library: &str, src: &Path, sha: &str, target: &Path, away: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    with_placed(root, |l| {
        let tmp = with_suffix(target, ".vd-new");
        let _ = fs::remove_file(&tmp);
        fs::hard_link(src, &tmp).with_context(|| tr!("io.creating", path = tmp.display()))?;
        away(target).inspect_err(|_| drop(fs::remove_file(&tmp)))?;
        fs::rename(&tmp, target).with_context(|| tr!("io.replacing", path = target.display()))?;
        l.note(library, sha, target, true);
        Ok(())
    })
}

/// Copies a file and hashes the copy; a wrong copy is taken away again.
fn copy_checked(src: &Path, to: &Path, sha: &str) -> Result<()> {
    if let Some(d) = to.parent() {
        fs::create_dir_all(d).with_context(|| tr!("io.creating", path = d.display()))?;
    }
    let r = fs::copy(src, to).map_err(anyhow::Error::from).and_then(|_| sha256_file(to));
    match r {
        Ok(h) if h.eq_ignore_ascii_case(sha) => Ok(()),
        r => {
            let _ = fs::remove_file(to);
            r?;
            bail!(tr!("libraries.not_the_right_file", path = src.display()))
        }
    }
}

// ---------------------------------------------------------------------------------------------
// What a layer gets

/// The library a layer's type names, when Vice Deck knows that version.
pub(crate) fn wanted<'a>(libs: &'a [Lib], id: &str, l: &Library) -> Option<&'a Lib> {
    libs.iter().find(|x| x.id == id && x.version == l.version)
}

pub fn is_shared(inst: &Install, id: &str) -> bool {
    inst.libraries.get(id).is_some_and(|v| v == SHARED)
}

/// Every library of the type that can be shared, for a layer that is new or switched over.
pub fn all_shared(kind: &Kind) -> BTreeMap<String, String> {
    let libs = catalog();
    kind.libraries
        .iter()
        .filter(|(id, l)| wanted(&libs, id, l).is_some())
        .map(|(id, _)| (id.clone(), SHARED.to_string()))
        .collect()
}

/// Sharing `id` would put a file in a layer that has none there and has a cache made without it.
/// With Direct3D 12 the layer then runs on another version and makes its pipelines again, so it
/// is only done when that library itself is picked. A layer that can't start without the library
/// (`required`) can't have made its cache without it: it gets it.
pub fn adds_to_a_used_layer(root: &Root, kind: &Kind, inst: &Install, id: &str) -> bool {
    let libs = catalog();
    let Some(l) = kind.libraries.get(id).filter(|l| !l.required) else { return false };
    let (Some(lib), Some(to)) = (wanted(&libs, id, l), l.place.as_deref().and_then(|p| place_dir(p, &exe_dir(root, inst)))) else { return false };
    !is_shared(inst, id) && !to.join(lib.first_file()).exists() && !crate::prepare::cache_is_empty(root, inst)
}

pub(crate) fn exe_dir(root: &Root, inst: &Install) -> PathBuf {
    root.resolve(&inst.exe).parent().unwrap_or(Path::new(".")).to_path_buf()
}

/// The folder in the layer that `place` names: always inside the exe's own folder.
pub fn place_dir(place: &str, exe_dir: &Path) -> Option<PathBuf> {
    let rest = Path::new(place.strip_prefix("{exeDir}")?.trim_start_matches(['\\', '/']));
    let inside = rest.components().next().is_some() && rest.components().all(|c| matches!(c, Part::Normal(_)));
    inside.then(|| exe_dir.join(rest))
}

/// Fills `inst.shared`: the folder (or file) of each library this layer has shared and that is
/// ready. One that isn't stays out, so the layer's own files are used.
pub fn effective(root: &Root, cfg: &Config, kind: &Kind, inst: &mut Install) {
    inst.shared.clear();
    let base = dir(root, cfg);
    let libs = catalog();
    for (id, l) in &kind.libraries {
        if !is_shared(inst, id) || l.place.is_some() {
            continue;
        }
        let Some(lib) = wanted(&libs, id, l) else { continue };
        match folder_for(root, &base, &libs, kind, inst, lib, l) {
            Ok(Some(d)) => {
                let p = if l.value == "file" { d.join(lib.first_file()) } else { d };
                inst.shared.insert(id.clone(), p);
            }
            Ok(None) => {}
            Err(x) => crate::log(root, &format!("shared {id} for {}: {x:#}", inst.name)),
        }
    }
}

fn folder_for(root: &Root, base: &Path, libs: &[Lib], kind: &Kind, inst: &Install, lib: &Lib, l: &Library) -> Result<Option<PathBuf>> {
    let mut together = vec![lib];
    for w in &l.with {
        let Some(x) = kind.libraries.get(w).and_then(|wl| wanted(libs, w, wl)) else { return Ok(None) };
        together.push(x);
    }
    let mut sources = vec![];
    for x in &together {
        let (state, files) = looked(base, x, Look::Changed);
        if state != State::Ready {
            return Ok(None);
        }
        sources.extend(files.into_iter().filter(|f| f.state == State::Ready).map(|f| (*x, f.name)));
    }
    let into = if l.per_layer {
        root.root.join("layers").join(&inst.id).join(&lib.id)
    } else if !l.with.is_empty() {
        base.join(&lib.id).join(format!("{}-with-{}", lib.version, l.with.join("-")))
    } else {
        return Ok(Some(lib.dir(base)));
    };
    with_placed(root, |list| {
        for (x, name) in &sources {
            let sha = x.files().find(|(_, n, _)| n == name).map_or("", |(.., s)| s);
            let to = into.join(name);
            if put(list, &x.id, &x.dir(base).join(name), sha, &to)? == Put::Blocked {
                // This folder is Vice Deck's own: whatever else got in goes out of the way.
                move_to_delete(&root.root, &to)?;
                put(list, &x.id, &x.dir(base).join(name), sha, &to)?;
            }
        }
        Ok(Some(into))
    })
}

/// The files that have to be in the layer's folder: (library, shared file, SHA-256, target).
fn to_place<'a>(base: &Path, libs: &'a [Lib], kind: &Kind, exe_dir: &Path, inst: &Install, how: Look) -> Vec<(&'a Lib, PathBuf, &'a str, PathBuf)> {
    let mut out = vec![];
    for (id, l) in &kind.libraries {
        let (Some(place), true) = (&l.place, is_shared(inst, id)) else { continue };
        let (Some(lib), Some(to)) = (wanted(libs, id, l), place_dir(place, exe_dir)) else { continue };
        if matches!(looked(base, lib, how).0, State::Ready) {
            for (_, name, sha) in lib.files() {
                out.push((lib, lib.dir(base).join(name), sha, to.join(name)));
            }
        }
    }
    out
}

pub(crate) fn is_link(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
}

/// Before a start: puts what has to be in the layer's folder there. Returns a note for each file
/// that isn't as it should be; none of them stops the start.
pub fn place(root: &Root, cfg: &Config, kind: &Kind, inst: &Install) -> Vec<String> {
    let libs = catalog();
    let todo = to_place(&dir(root, cfg), &libs, kind, &exe_dir(root, inst), inst, Look::Changed);
    if todo.is_empty() {
        return vec![];
    }
    with_placed(root, |l| {
        let mut notes = vec![];
        for (lib, src, sha, to) in todo {
            // A folder that is a link leads somewhere else: nothing is written through it.
            let r = if to.parent().is_some_and(is_link) { Ok(Put::Blocked) } else { put(l, &lib.id, &src, sha, &to) };
            match r {
                Ok(Put::Blocked) => notes.push(tr!("libraries.place_blocked", path = to.display(), label = lib.label())),
                Ok(_) => {}
                Err(x) => notes.push(format!("{}: {x:#}", to.display())),
            }
        }
        notes
    })
}

/// Windows can load it: a program file starts with "MZ". (A download that broke off can leave a
/// file of the right size with nothing in it.)
fn is_program(p: &Path) -> bool {
    use std::io::Read;
    let mut b = [0u8; 2];
    fs::File::open(p).and_then(|mut f| f.read_exact(&mut b)).is_ok() && &b == b"MZ"
}

/// Before a start, for a library that has to be `beside` another one: links its files into that
/// one's folder, going by the variables the layer is about to get.
///
/// VODKA finds Frame Warp's file wherever `LARP_LATEWARP_PATH` says, but NVIDIA's NGX has been set
/// up by Streamline by then, with only Streamline's folder and `LARP_DLSS_PATH`, and refuses Frame
/// Warp (0xBAD0000B) when the file is in neither.
pub fn place_beside(root: &Root, kind: &Kind, inst: &Install, env: &[(String, String)]) -> Vec<String> {
    let exe_dir = exe_dir(root, inst);
    let told = |id: &str| {
        let var = kind.library_env(id)?;
        let v = env.iter().find(|(k, _)| k.eq_ignore_ascii_case(var))?.1.trim();
        (!v.is_empty()).then(|| PathBuf::from(v))
    };
    let mut notes = vec![];
    for (id, l) in kind.libraries.iter().filter(|(_, l)| !l.beside.is_empty()) {
        let streamline = told("streamline").unwrap_or_else(|| exe_dir.join("streamline"));
        let Some(to) = told(&l.beside).or(Some(streamline)).filter(|d| d.is_dir()) else { continue };
        let libs = catalog();
        let Some(lib) = libs.iter().find(|x| x.id == *id) else { continue };
        // Where the layer itself looks, in its order.
        let from: Vec<PathBuf> = told(id).into_iter().chain([to.clone(), exe_dir.clone(), exe_dir.join("dlss"), exe_dir.join("streamline")]).collect();
        for (_, name, _) in lib.files() {
            let target = to.join(name);
            if is_program(&target) && !with_placed(root, |p| p.files.contains_key(&key(&target))) {
                continue;
            }
            let Some(src) = from.iter().map(|d| d.join(name)).find(|p| *p != target && is_program(p)) else {
                if target.exists() && !is_program(&target) {
                    notes.push(tr!("libraries.not_a_program", path = target.display()));
                }
                continue;
            };
            let r = if is_link(&to) {
                Ok(Put::Blocked)
            } else {
                sha256_file(&src).and_then(|sha| with_placed(root, |p| put(p, id, &src, &sha, &target)))
            };
            match r {
                Ok(Put::Blocked) if is_program(&target) => {}
                Ok(Put::Blocked) if target.exists() => notes.push(tr!("libraries.not_a_program", path = target.display())),
                Ok(Put::Blocked) => notes.push(tr!("libraries.place_blocked", path = target.display(), label = lib.label())),
                Ok(_) => {}
                Err(x) => notes.push(format!("{}: {x:#}", target.display())),
            }
        }
    }
    notes
}

/// A layer that stops sharing `id` keeps the files it has as real files of its own.
fn unplace(root: &Root, kind: &Kind, inst: &Install, id: &str) -> Result<()> {
    let Some(d) = kind.libraries.get(id).and_then(|l| l.place.as_deref()).and_then(|p| place_dir(p, &exe_dir(root, inst))) else {
        return Ok(());
    };
    let names: Vec<String> = catalog().iter().filter(|l| l.id == id).flat_map(|l| l.files().map(|f| f.1.to_string()).collect::<Vec<_>>()).collect();
    with_placed(root, |l| {
        for name in names {
            let p = d.join(name);
            let Some(r) = l.files.get(&key(&p)).cloned() else { continue };
            if r.linked && p.is_file() && file_id(&p).unwrap_or_default() == r.file_id {
                let tmp = with_suffix(&p, ".vd-new");
                fs::copy(&p, &tmp).with_context(|| tr!("io.copying", path = p.display()))?;
                fs::rename(&tmp, &p).inspect_err(|_| drop(fs::remove_file(&tmp))).with_context(|| tr!("io.replacing", path = p.display()))?;
            }
            l.files.remove(&key(&p));
        }
        Ok(())
    })
}

pub(crate) fn kind_of(root: &Root, kinds: &Kinds, inst: &Install) -> Option<Kind> {
    kinds.for_version(&inst.kind, crate::caps::version_of(&root.resolve(&inst.exe), &inst.name))
}

/// For the layer's page and the Play panel: shared libraries that can't be used now. Reads sizes
/// and dates only.
pub fn warnings(root: &Root, cfg: &Config, kinds: &Kinds, inst: &Install) -> Vec<String> {
    if inst.libraries.is_empty() {
        return vec![];
    }
    let Some(kind) = kinds.kinds.get(&inst.kind) else { return vec![] };
    let (base, libs) = (dir(root, cfg), catalog());
    let (mut missing, mut damaged) = (vec![], vec![]);
    for (id, l) in kind.libraries.iter().filter(|(id, _)| is_shared(inst, id)) {
        let Some(lib) = wanted(&libs, id, l) else { continue };
        match looked(&base, lib, Look::Quick).0 {
            State::Damaged => damaged.push(lib.label()),
            State::Missing | State::Partial if l.required => missing.push(lib.label()),
            _ => {}
        }
    }
    let mut v = vec![];
    if !damaged.is_empty() {
        v.push(tr!("libraries.damaged_not_used", names = damaged.join(", ")));
    }
    if !missing.is_empty() {
        v.push(tr!("libraries.missing_not_used", names = missing.join(", ")));
    }
    v
}

// ---------------------------------------------------------------------------------------------
// Filling and looking after the folder

/// The libraries a file belongs to, by its SHA-256.
fn homes<'a>(libs: &'a [Lib], sha: &str) -> Vec<(&'a Lib, &'a str)> {
    libs.iter()
        .flat_map(|l| l.files().filter(|(.., s)| s.eq_ignore_ascii_case(sha)).map(move |(_, n, _)| (l, n)))
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Added {
    pub added: Vec<String>,
    pub refused: Vec<String>,
}

/// Puts files in the libraries folder. Which library a file belongs to goes by its SHA-256, never
/// by its name; a file nobody named there is refused.
pub fn add_files(root: &Root, base: &Path, files: &[PathBuf]) -> Result<Added> {
    let libs = catalog();
    let mut out = Added::default();
    for f in files {
        let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let sha = sha256_file(f)?;
        let homes = homes(&libs, &sha);
        if homes.is_empty() {
            out.refused.push(name);
            continue;
        }
        for (lib, file) in homes {
            let to = lib.dir(base).join(file);
            if to.is_file() {
                if sha256_file(&to)? == sha {
                    continue;
                }
                move_to_delete(&root.root, &to)?;
            }
            let tmp = with_suffix(&to, ".vd-new");
            copy_checked(f, &tmp, &sha)?;
            fs::rename(&tmp, &to).with_context(|| tr!("io.replacing", path = to.display()))?;
            crate::log(root, &format!("libraries: {} added from {}", to.display(), f.display()));
            out.added.push(format!("{} ({})", file, lib.label()));
        }
    }
    for l in &libs {
        looked(base, l, Look::Changed);
    }
    Ok(out)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub library: String,
    pub label: String,
    pub name: String,
    pub path: String,
    pub bytes: u64,
}

/// Files the libraries folder lacks that are on this PC already: in the layers' folders, the
/// folders chosen for them, and Downloads.
pub fn find(root: &Root, cfg: &Config, only: Option<&str>) -> Vec<Found> {
    let mut places: Vec<(PathBuf, u32)> = vec![];
    for i in &cfg.installs {
        places.push((exe_dir(root, i), 3));
        let chosen = [&i.dlss_path, &i.streamline_dir, &i.sdl_path, &i.dlss5_dir];
        for d in chosen.into_iter().chain(i.file_dirs.values()).filter(|d| !d.trim().is_empty()) {
            places.push((root.resolve(d), 2));
        }
    }
    if let Ok(home) = std::env::var("USERPROFILE") {
        places.push((PathBuf::from(home).join("Downloads"), 2));
    }
    find_in(&dir(root, cfg), &places, only)
}

fn find_in(base: &Path, places: &[(PathBuf, u32)], only: Option<&str>) -> Vec<Found> {
    // Lower-case file name → every (library, file, SHA-256) that is still missing.
    let libs = catalog();
    let mut need: BTreeMap<String, Vec<(&Lib, &str, &str)>> = BTreeMap::new();
    for l in libs.iter().filter(|l| only.is_none_or(|o| o == l.id)) {
        let (_, files) = looked(base, l, Look::Changed);
        for (_, name, sha) in l.files() {
            if files.iter().any(|f| f.name == name && f.state != State::Ready) {
                let short = name.rsplit('/').next().unwrap_or(name).to_lowercase();
                need.entry(short).or_default().push((l, name, sha));
            }
        }
    }
    let mut out = vec![];
    let mut seen: Vec<PathBuf> = vec![];
    for (d, depth) in places {
        search(d, *depth, base, &mut seen, &mut need, &mut out);
    }
    out
}

fn search(d: &Path, depth: u32, base: &Path, seen: &mut Vec<PathBuf>, need: &mut BTreeMap<String, Vec<(&Lib, &str, &str)>>, out: &mut Vec<Found>) {
    if need.is_empty() || d == base {
        return;
    }
    let Ok(rd) = fs::read_dir(d) else { return };
    for e in rd.flatten() {
        let (p, name) = (e.path(), e.file_name().to_string_lossy().to_lowercase());
        if p.is_dir() {
            // NVIDIA's development builds have the same names; a layer's cache and data are big.
            if depth > 0 && !["development", "cache", "data", "game"].contains(&name.as_str()) {
                search(&p, depth - 1, base, seen, need, out);
            }
            continue;
        }
        let Some(list) = need.get_mut(&name) else { continue };
        if seen.contains(&p) {
            continue;
        }
        seen.push(p.clone());
        let Ok(sha) = sha256_file(&p) else { continue };
        list.retain(|(lib, file, want)| {
            let hit = want.eq_ignore_ascii_case(&sha);
            if hit {
                out.push(Found {
                    library: lib.id.clone(),
                    label: lib.label().into(),
                    name: file.to_string(),
                    path: p.display().to_string(),
                    bytes: stamp(&p).map_or(0, |s| s.0),
                });
            }
            !hit
        });
        if list.is_empty() {
            need.remove(&name);
        }
    }
}

/// Takes the damaged files of a library out (to `_to_delete`) and brings back what this PC has a
/// good copy of. The rest has to be downloaded.
pub fn repair(root: &Root, cfg: &Config, id: &str, version: &str) -> Result<()> {
    let base = dir(root, cfg);
    let libs = catalog();
    let lib = libs.iter().find(|l| l.id == id && l.version == version).with_context(|| tr!("libraries.unknown", id = id))?;
    let (_, files) = looked(&base, lib, Look::All);
    for f in files.iter().filter(|f| f.state == State::Damaged) {
        move_to_delete(&root.root, &lib.dir(&base).join(&f.name))?;
    }
    let found: Vec<PathBuf> = find(root, cfg, Some(id)).iter().map(|f| PathBuf::from(&f.path)).collect();
    add_files(root, &base, &found)?;
    Ok(())
}

/// Uses another folder. `copy`: the good files go there too, each one checked; the old folder
/// stays as it is. Returns the number of files copied.
pub fn copy_to(root: &Root, from: &Path, to: &Path) -> Result<usize> {
    copy_some(root, from, to, |_| true)
}

fn copy_some(root: &Root, from: &Path, to: &Path, take: impl Fn(&Lib) -> bool) -> Result<usize> {
    let mut n = 0;
    for lib in catalog().into_iter().filter(take) {
        let (_, files) = looked(from, &lib, Look::Changed);
        for f in files.iter().filter(|f| f.state == State::Ready) {
            let (src, dest) = (lib.dir(from).join(&f.name), lib.dir(to).join(&f.name));
            let sha = lib.files().find(|(_, x, _)| *x == f.name).map_or("", |(.., s)| s).to_string();
            if dest.is_file() {
                if sha256_file(&dest)?.eq_ignore_ascii_case(&sha) {
                    continue;
                }
                move_to_delete(&root.root, &dest)?;
            }
            let tmp = with_suffix(&dest, ".vd-new");
            copy_checked(&src, &tmp, &sha)?;
            fs::rename(&tmp, &dest).with_context(|| tr!("io.replacing", path = dest.display()))?;
            n += 1;
        }
        looked(to, &lib, Look::Changed);
    }
    Ok(n)
}

fn layers<'a>(root: &Root, cfg: &'a Config, kinds: &Kinds) -> Vec<(&'a Install, Kind)> {
    cfg.installs.iter().filter_map(|i| Some((i, kind_of(root, kinds, i)?))).collect()
}

/// The layers that use a library: by name, or as part of another one's folder.
fn used_by<'a>(layers: &[(&'a Install, Kind)], lib: &Lib) -> Vec<&'a Install> {
    layers
        .iter()
        .filter(|(i, k)| {
            k.libraries.iter().filter(|(id, _)| is_shared(i, id)).any(|(id, l)| {
                let is = |id: &str, version: &str| lib.id == id && lib.version == version;
                is(id, &l.version) || l.with.iter().any(|w| k.libraries.get(w).is_some_and(|x| is(w, &x.version)))
            })
        })
        .map(|(i, _)| *i)
        .collect()
}

/// One shared library a portable copy takes along.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Take {
    pub label: String,
    /// The layers that use it (ids).
    pub layers: Vec<String>,
    pub bytes: u64,
    /// False when it is missing or damaged here: the copy's layers can't use it either.
    pub ready: bool,
    #[serde(skip)]
    id: String,
    #[serde(skip)]
    version: String,
    /// Its folder, and its place inside the libraries folder.
    #[serde(skip)]
    pub dir: PathBuf,
    #[serde(skip)]
    pub place: PathBuf,
    /// Wrong files, which stay behind.
    #[serde(skip)]
    pub bad: Vec<PathBuf>,
}

/// For a portable copy of these layers: each shared library they use, wherever the libraries
/// folder is.
pub fn for_copy(root: &Root, cfg: &Config, kinds: &Kinds, ids: &[String]) -> Vec<Take> {
    let base = dir(root, cfg);
    let mut all = layers(root, cfg, kinds);
    all.retain(|(i, _)| ids.contains(&i.id));
    let mut out = vec![];
    for l in catalog() {
        let users: Vec<String> = used_by(&all, &l).iter().map(|i| i.id.clone()).collect();
        if users.is_empty() {
            continue;
        }
        let (state, files) = looked(&base, &l, Look::Changed);
        out.push(Take {
            label: l.label().into(),
            layers: users,
            bytes: files.iter().filter(|f| f.state == State::Ready).map(|f| f.bytes).sum(),
            ready: state == State::Ready,
            dir: l.dir(&base),
            place: Path::new(&l.id).join(&l.version),
            bad: files.iter().filter(|f| f.state == State::Damaged).map(|f| l.dir(&base).join(&f.name)).collect(),
            id: l.id,
            version: l.version,
        });
    }
    out
}

/// After the files of a portable copy are there: every library file is hashed (a wrong one is
/// copied again), and the copy knows which files in its layers came from the libraries.
/// `folders`: each layer's folder here and in the copy.
pub fn finish_copy(root: &Root, cfg: &Config, dest: &Path, taken: &[Take], folders: &[(PathBuf, PathBuf)]) -> Result<()> {
    let there = Root { exe_dir: dest.into(), root: dest.into(), portable: true };
    copy_some(&there, &dir(root, cfg), &default_dir(&there), |l| taken.iter().any(|t| t.id == l.id && t.version == l.version))?;
    let here = read_placed(root);
    with_placed(&there, |list| {
        for (k, r) in &here.files {
            for (from, to) in folders {
                let Ok(rest) = Path::new(k).strip_prefix(key(from)) else { continue };
                let p = to.join(rest);
                if p.is_file() {
                    list.files.insert(key(&p), PlacedFile { linked: false, file_id: String::new(), ..r.clone() });
                }
            }
        }
    });
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The pages

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PartView {
    id: String,
    label: String,
    purpose: String,
    extra: bool,
    state: State,
    /// There is a download for it (else it can only be added from a file).
    can_get: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryView {
    id: String,
    version: String,
    label: String,
    purpose: String,
    optional: bool,
    folder: String,
    state: State,
    bytes: u64,
    parts: Vec<PartView>,
    damaged: Vec<String>,
    used_by: Vec<String>,
    /// Layers whose type names it, used or not.
    wanted_by: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayerUse {
    id: String,
    name: String,
    /// How many of the libraries it can share it does share.
    shared: usize,
    of: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    dir: String,
    default_dir: String,
    custom: bool,
    in_one_drive: bool,
    /// A portable Vice Deck with its libraries elsewhere: they stay behind when it is moved.
    outside: bool,
    through_link: bool,
    libraries: Vec<LibraryView>,
    layers: Vec<LayerUse>,
}

fn worst(states: impl Iterator<Item = State> + Clone) -> State {
    let any = |s: State| states.clone().any(|x| x == s);
    let all_missing = states.clone().all(|x| x == State::Missing);
    match () {
        _ if any(State::Damaged) => State::Damaged,
        _ if all_missing => State::Missing,
        _ if any(State::Missing) => State::Partial,
        _ if any(State::Unchecked) => State::Unchecked,
        _ => State::Ready,
    }
}

fn in_one_drive(p: &Path) -> bool {
    let p = key(p);
    ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .filter(|d| !d.trim().is_empty())
        .any(|d| Path::new(&p).starts_with(key(Path::new(&d))))
}

/// A junction or symlink is somewhere in the path.
fn through_link(p: &Path) -> bool {
    p.ancestors().any(is_link)
}

fn view(root: &Root, cfg: &Config, kinds: &Kinds, how: Look) -> View {
    let base = dir(root, cfg);
    let of_kind = layers(root, cfg, kinds);
    let libs = catalog();
    let libraries = libs
        .iter()
        .map(|l| {
            let (state, files) = looked(&base, l, how);
            LibraryView {
                id: l.id.clone(),
                version: l.version.clone(),
                label: l.label().into(),
                purpose: l.parts.iter().find(|p| !p.extra).map(|p| p.purpose.clone()).unwrap_or_default(),
                optional: l.parts.iter().any(|p| p.optional),
                folder: l.dir(&base).display().to_string(),
                state,
                bytes: files.iter().map(|f| f.bytes).sum(),
                damaged: files.iter().filter(|f| f.state == State::Damaged).map(|f| f.name.clone()).collect(),
                parts: l
                    .parts
                    .iter()
                    .map(|p| PartView {
                        id: p.id.clone(),
                        label: p.label.clone(),
                        purpose: p.purpose.clone(),
                        extra: p.extra,
                        state: worst(files.iter().filter(|f| f.part == p.id).map(|f| f.state)),
                        can_get: p.archive.is_some() || p.base.is_some(),
                    })
                    .collect(),
                used_by: used_by(&of_kind, l).into_iter().map(|i| i.name.clone()).collect(),
                wanted_by: of_kind
                    .iter()
                    .filter(|(_, k)| k.libraries.get(&l.id).is_some_and(|x| x.version == l.version))
                    .map(|(i, _)| i.name.clone())
                    .collect(),
            }
        })
        .collect();
    View {
        custom: !cfg.libraries_dir.trim().is_empty(),
        default_dir: default_dir(root).display().to_string(),
        in_one_drive: in_one_drive(&base),
        outside: root.portable && !Path::new(&key(&base)).starts_with(key(&root.root)),
        through_link: through_link(&base),
        dir: base.display().to_string(),
        libraries,
        layers: of_kind
            .iter()
            .map(|(i, k)| {
                let can = all_shared(k);
                LayerUse {
                    id: i.id.clone(),
                    name: i.name.clone(),
                    shared: can.keys().filter(|id| is_shared(i, id)).count(),
                    of: can.keys().filter(|id| !adds_to_a_used_layer(root, k, i, id)).count(),
                }
            })
            .collect(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayerLibrary {
    id: String,
    label: String,
    purpose: String,
    /// `shared`, `folder` (one of its own), `beside` (the exe) or `none`.
    from: String,
    /// The folder in use, or the one it would be looked for in.
    folder: String,
    /// The shared one, whether this layer uses it or not.
    state: State,
    /// How it is in the layer's folder, for one that has to be there and is shared.
    placed: Option<Put>,
    /// The components of the Files tab it covers.
    components: Vec<String>,
    /// What else names the folder, and wins: a line of the layer's, or its `env.ini`.
    set_by: Option<String>,
    /// See `adds_to_a_used_layer`.
    adds: bool,
}

/// What else names the library's folder for this layer, and wins over the shared one: its
/// `env.ini`, a line or found variable of its own, or a line for every layer.
pub(crate) fn set_by(cfg: &Config, kind: &Kind, inst: &Install, exe_dir: &Path, l: &Library) -> Option<String> {
    let vars: Vec<String> = l.env.iter().chain(&l.also_env).map(|v| v.to_ascii_uppercase()).collect();
    let known = |k: &str| Some(k.trim().to_ascii_uppercase()).filter(|k| vars.contains(k));
    let sets = |line: &str| known(line.split_once('=')?.0);
    let env_ini = fs::read_to_string(exe_dir.join("env.ini")).unwrap_or_default();
    env_ini
        .lines()
        .find_map(sets)
        .map(|v| format!("env.ini: {v}"))
        .or_else(|| inst.extra_env.iter().find_map(|x| sets(x)))
        .or_else(|| inst.found_env.iter().filter(|(_, v)| !v.trim().is_empty()).find_map(|(k, _)| known(k)))
        .or_else(|| cfg.global_env_for(inst, kind.prefix()).iter().find_map(|(k, _)| known(k)))
}

fn layer_view(root: &Root, cfg: &Config, kinds: &Kinds, inst: &Install) -> Vec<LayerLibrary> {
    let Some(kind) = kind_of(root, kinds, inst) else { return vec![] };
    let (base, libs, exe) = (dir(root, cfg), catalog(), exe_dir(root, inst));
    let mut own = inst.clone();
    own.shared.clear();
    let mut now = inst.clone();
    effective(root, cfg, &kind, &mut now);
    let mut out = vec![];
    for (id, l) in &kind.libraries {
        let Some(lib) = wanted(&libs, id, l) else { continue };
        let Some(first) = lib.parts.iter().find(|p| !p.extra) else { continue };
        let (state, _) = looked(&base, lib, Look::Changed);
        let shared = is_shared(inst, id);
        let (own_dir, chosen) = component_dir(&own, root, first);
        let there = first.check.iter().any(|n| own_dir.join(n).is_file());
        let placed = match &l.place {
            Some(p) if shared => place_dir(p, &exe).map(|to| {
                let list = read_placed(root);
                let name = lib.first_file();
                let sha = lib.files().next().map_or("", |f| f.2);
                put_state(&list, &lib.dir(&base).join(name), sha, &to.join(name))
            }),
            _ => None,
        };
        let set_by = set_by(cfg, &kind, inst, &exe, l);
        out.push(LayerLibrary {
            id: id.clone(),
            label: lib.label().into(),
            purpose: first.purpose.clone(),
            from: match () {
                _ if shared => SHARED,
                _ if chosen => "folder",
                _ if there => "beside",
                _ => "none",
            }
            .into(),
            folder: match now.shared.get(id) {
                Some(p) if p.is_file() => p.parent().unwrap_or(p).display().to_string(),
                Some(p) => p.display().to_string(),
                None => own_dir.display().to_string(),
            },
            state,
            placed,
            components: lib.parts.iter().map(|p| p.id.clone()).collect(),
            set_by,
            adds: adds_to_a_used_layer(root, &kind, inst, id),
        });
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Commands

pub(crate) type S<'a> = Managed<'a, Arc<AppState>>;
pub(crate) type R<T> = std::result::Result<T, String>;

/// Off the window's thread: hashing a new library takes a few seconds.
pub(crate) async fn work<T: Send + 'static>(st: S<'_>, f: impl FnOnce(&AppState, Config, Kinds) -> Result<T> + Send + 'static) -> R<T> {
    let st = st.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (cfg, kinds) = (st.cfg.lock().unwrap().clone(), st.kinds.lock().unwrap().clone());
        f(&st, cfg, kinds).map_err(|x| format!("{x:#}"))
    })
    .await
    .map_err(|x| x.to_string())?
}

/// `check`: hash every file again, whatever its date says.
#[tauri::command]
pub async fn libraries_view(st: S<'_>, check: bool) -> R<View> {
    work(st, move |st, cfg, kinds| Ok(view(&st.root, &cfg, &kinds, if check { Look::All } else { Look::Changed }))).await
}

#[tauri::command]
pub async fn libraries_layer(st: S<'_>, install_id: String) -> R<Vec<LayerLibrary>> {
    work(st, move |st, cfg, kinds| {
        let inst = cfg.install(&install_id).with_context(|| tr!("main.add_an_install_first"))?;
        Ok(layer_view(&st.root, &cfg, &kinds, inst))
    })
    .await
}

#[tauri::command]
pub async fn libraries_find(st: S<'_>) -> R<Vec<Found>> {
    work(st, |st, cfg, _| Ok(find(&st.root, &cfg, None))).await
}

#[tauri::command]
pub async fn libraries_add(st: S<'_>, files: Vec<String>) -> R<Added> {
    work(st, move |st, cfg, _| {
        crate::assert_quiet(st)?;
        let files: Vec<PathBuf> = files.into_iter().map(PathBuf::from).collect();
        add_files(&st.root, &dir(&st.root, &cfg), &files)
    })
    .await
}

#[tauri::command]
pub async fn libraries_repair(st: S<'_>, id: String, version: String) -> R<()> {
    work(st, move |st, cfg, _| {
        crate::assert_quiet(st)?;
        repair(&st.root, &cfg, &id, &version)
    })
    .await
}

/// Moves the libraries no layer uses to `_to_delete`. Returns their names.
#[tauri::command]
pub async fn libraries_remove_unused(st: S<'_>) -> R<Vec<String>> {
    work(st, |st, cfg, kinds| {
        crate::assert_quiet(st)?;
        remove_unused(&st.root, &cfg, &kinds)
    })
    .await
}

fn remove_unused(root: &Root, cfg: &Config, kinds: &Kinds) -> Result<Vec<String>> {
    let base = dir(root, cfg);
    let all = layers(root, cfg, kinds);
    let mut out = vec![];
    for l in catalog() {
        let d = l.dir(&base);
        if used_by(&all, &l).is_empty() {
            // Its folders joined with another library go with it.
            let joined = format!("{}-with-", l.version);
            let with = fs::read_dir(base.join(&l.id)).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&joined));
            for x in with.map(|e| e.path()).chain([d]).filter(|x| x.is_dir()) {
                let to = move_to_delete(&root.root, &x)?;
                crate::log(root, &format!("libraries: {} is used by no layer: moved to {}", x.display(), to.display()));
                if !out.iter().any(|n| n == l.label()) {
                    out.push(l.label().to_string());
                }
            }
        }
        looked(&base, &l, Look::Changed);
    }
    Ok(out)
}

/// Another libraries folder ("" = the usual one).
#[tauri::command]
pub async fn libraries_set_dir(st: S<'_>, path: String, copy: bool) -> R<usize> {
    work(st, move |st, cfg, _| {
        crate::assert_quiet(st)?;
        let root = &st.root;
        let was = dir(root, &cfg);
        let to = if path.trim().is_empty() { default_dir(root) } else { root.resolve(&path) };
        if to != was && (to.starts_with(&was) || was.starts_with(&to)) {
            bail!(tr!("libraries.folder_inside_the_other", path = was.display()));
        }
        fs::create_dir_all(&to).with_context(|| tr!("io.creating", path = to.display()))?;
        let n = if copy && to != was { copy_to(root, &was, &to)? } else { 0 };
        let mut c = st.cfg.lock().unwrap();
        c.libraries_dir = if to == default_dir(root) { String::new() } else { root.store(&to.display().to_string()) };
        c.save(root)?;
        crate::log(root, &format!("libraries folder: {} ({n} files copied)", to.display()));
        Ok(n)
    })
    .await
}

/// Shares libraries with layers, or stops it. No layers = all; no libraries = every one the
/// layer's type names. Returns what couldn't be put in a layer's folder.
#[tauri::command]
pub async fn libraries_use(st: S<'_>, install_ids: Vec<String>, libraries: Vec<String>, on: bool) -> R<Vec<String>> {
    work(st, move |st, _, kinds| {
        crate::assert_quiet(st)?;
        let mut cfg = st.cfg.lock().unwrap();
        let notes = share(&st.root, &mut cfg, &kinds, &install_ids, &libraries, on)?;
        cfg.save(&st.root)?;
        Ok(notes)
    })
    .await
}

fn share(root: &Root, cfg: &mut Config, kinds: &Kinds, layers: &[String], libraries: &[String], on: bool) -> Result<Vec<String>> {
    let mut notes = vec![];
    let seen = cfg.clone();
    for i in cfg.installs.iter_mut().filter(|i| layers.is_empty() || layers.contains(&i.id)) {
        let Some(kind) = kind_of(root, kinds, i) else { continue };
        let ids: Vec<String> = all_shared(&kind)
            .into_keys()
            .filter(|id| if libraries.is_empty() { !(on && adds_to_a_used_layer(root, &kind, i, id)) } else { libraries.contains(id) })
            .collect();
        for id in &ids {
            if on {
                i.libraries.insert(id.clone(), SHARED.into());
            } else {
                unplace(root, &kind, i, id)?;
                i.libraries.remove(id);
            }
        }
        if on {
            notes.extend(place(root, &seen, &kind, i).into_iter().map(|n| format!("{}: {n}", i.name)));
        }
        crate::log(root, &format!("{}: {} {}", i.name, if on { "shares" } else { "no longer shares" }, ids.join(", ")));
    }
    Ok(notes)
}

/// Moves the different files in the layer's folder to `_to_delete` and puts the shared ones there.
#[tauri::command]
pub async fn libraries_replace(st: S<'_>, install_id: String, library: String) -> R<()> {
    work(st, move |st, cfg, kinds| {
        crate::assert_quiet(st)?;
        let inst = cfg.install(&install_id).with_context(|| tr!("main.add_an_install_first"))?;
        let kind = kind_of(&st.root, &kinds, inst).with_context(|| tr!("main.unknown_kind", kind = inst.kind))?;
        replace(&st.root, &cfg, &kind, inst, &library)
    })
    .await
}

fn replace(root: &Root, cfg: &Config, kind: &Kind, inst: &Install, library: &str) -> Result<()> {
    let libs = catalog();
    let todo = to_place(&dir(root, cfg), &libs, kind, &exe_dir(root, inst), inst, Look::Changed);
    with_placed(root, |l| {
        for (lib, src, sha, to) in todo.iter().filter(|t| t.0.id == library) {
            if to.parent().is_some_and(is_link) {
                bail!(tr!("libraries.place_blocked", path = to.display(), label = lib.label()));
            }
            if put_state(l, src, sha, to) == Put::Blocked {
                move_to_delete(&root.root, to)?;
            }
            put(l, &lib.id, src, sha, to)?;
        }
        Ok(())
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::model::Player;
    use crate::run::{Mode, Parts, assemble};
    use crate::setup::{RtFile, Runtimes};
    use std::cell::RefCell;

    thread_local! {
        /// Made-up libraries in place of the real list, so a test can write their files.
        pub static RUNTIMES: RefCell<Option<Runtimes>> = const { RefCell::new(None) };
    }

    fn sha(text: &str) -> String {
        crate::util::hex(&<sha2::Sha256 as sha2::Digest>::digest(text))
    }

    /// The real list, with each file's right content being `<component> <file>`.
    fn made_up() {
        let mut rt = runtimes();
        rt.components.retain(|c| !c.library.is_empty());
        for c in &mut rt.components {
            c.files = c.check.iter().map(|n| RtFile { name: n.clone(), sha256: sha(&format!("{} {n}", c.id)), size: None }).collect();
        }
        RUNTIMES.with(|r| *r.borrow_mut() = Some(rt));
    }

    pub(crate) fn write(p: &Path, text: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    /// Every library, right and whole.
    pub(crate) fn fill(base: &Path) {
        for l in catalog() {
            for (part, name, _) in l.files() {
                write(&l.dir(base).join(name), &format!("{} {name}", part.id));
            }
        }
    }

    pub(crate) fn layer(t: &Path, id: &str, kind: &str) -> Install {
        write(&t.join(id).join("x.exe"), "exe");
        Install { id: id.into(), name: id.into(), kind: kind.into(), exe: t.join(id).join("x.exe").display().to_string(), ..Default::default() }
    }

    pub(crate) struct Pc {
        pub t: tempfile::TempDir,
        pub root: Root,
        pub cfg: Config,
        pub kinds: Kinds,
    }

    pub(crate) fn pc(layers: &[(&str, &str)]) -> Pc {
        made_up();
        let t = tempfile::tempdir().unwrap();
        let at = t.path().join("vice-deck");
        fs::create_dir_all(&at).unwrap();
        let root = Root { exe_dir: at.clone(), root: at, portable: true };
        let installs = layers.iter().map(|(id, k)| layer(t.path(), id, k)).collect();
        let cfg = Config { installs, game_dir: "G:\\Game".into(), ..Default::default() };
        fill(&dir(&root, &cfg));
        Pc { t, root, cfg, kinds: Kinds::built_in() }
    }

    impl Pc {
        pub(crate) fn share(&mut self, on: bool) -> Vec<String> {
            share(&self.root, &mut self.cfg, &self.kinds, &[], &[], on).unwrap()
        }
        /// What a start of layer `n` gets, with these options.
        fn env(&self, n: usize, options: &[(&str, &str)]) -> BTreeMap<String, String> {
            let mut inst = self.cfg.installs[n].clone();
            let kind = &self.kinds.kinds[&inst.kind];
            inst.options.extend(options.iter().map(|(k, v)| (k.to_string(), v.to_string())));
            effective(&self.root, &self.cfg, kind, &mut inst);
            let (_, env) = assemble(std::iter::empty(), &Parts {
                cfg: &self.cfg,
                root: &self.root,
                kinds: &self.kinds,
                inst: &inst,
                kind,
                player: &Player::default(),
                mode: Mode::Play,
                data_dir: Path::new("P:\\data"),
                player_mods: Path::new("P:\\mods"),
                version: None,
                dlss5_env: &[],
                args: &[],
                extra_env: &[],
            });
            env.into_iter().collect()
        }
        fn place(&self, n: usize) -> Vec<String> {
            let i = &self.cfg.installs[n];
            place(&self.root, &self.cfg, &self.kinds.kinds[&i.kind], i)
        }
        pub(crate) fn base(&self) -> PathBuf {
            dir(&self.root, &self.cfg)
        }
        pub(crate) fn sdk(&self, id: &str) -> PathBuf {
            self.t.path().join(id).join("D3D12").join("D3D12Core.dll")
        }
    }

    #[test]
    fn the_folder_is_beside_the_data_in_both_modes() {
        let cfg = Config::default();
        let deck = Root { exe_dir: "D:\\Vice Deck".into(), root: "D:\\Vice Deck".into(), portable: true };
        assert_eq!(dir(&deck, &cfg), Path::new("D:\\Vice Deck\\libraries"));
        let set_up = Root { exe_dir: "C:\\Program Files\\Vice Deck".into(), root: "C:\\Data\\playthrough-launcher".into(), portable: false };
        assert_eq!(dir(&set_up, &cfg), Path::new("C:\\Data\\playthrough-launcher\\libraries"));
        // One inside the portable folder is kept as a relative path, so it moves along.
        let c = Config { libraries_dir: deck.store("D:\\Vice Deck\\libs"), ..Default::default() };
        assert_eq!(c.libraries_dir, ".\\libs");
        let moved = Root { exe_dir: "E:\\Deck".into(), root: "E:\\Deck".into(), portable: true };
        assert_eq!(dir(&moved, &c), Path::new("E:\\Deck\\libs"));
    }

    #[test]
    fn two_layers_use_one_dlss_folder_and_nothing_is_copied() {
        let mut p = pc(&[("one", "vodka"), ("two", "larp-more-better")]);
        assert!(!p.env(0, &[]).contains_key("LARP_DLSS_PATH"), "nothing changes until it is asked for");
        assert_eq!(p.share(true), Vec::<String>::new());
        let dlss = p.base().join("dlss").join("310.9.16").display().to_string();
        for n in [0, 1] {
            let e = p.env(n, &[]);
            assert_eq!(e["LARP_DLSS_PATH"], dlss);
            assert!(e["LARP_STREAMLINE_DIR"].ends_with("streamline\\2.14.16"));
            assert!(e["LARP_FSR_PATH"].ends_with("fsr\\2.4.0") && e["LARP_XESS_PATH"].ends_with("xess\\3.0.2"));
        }
        // Only what has to be in the layer is there, and it is the same file on the disk.
        let names: Vec<String> = fs::read_dir(p.t.path().join("one")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names.len(), 3, "{names:?}");
        assert!(["D3D12", "dlss-nr-compat", "x.exe"].iter().all(|n| names.iter().any(|x| x == n)));
        let src = p.base().join("d3d12").join("1.620.2").join("D3D12Core.dll");
        assert_eq!(file_id(&p.sdk("one")), file_id(&src));
        assert_eq!(file_id(&p.sdk("two")), file_id(&src));
        assert!(p.place(0).is_empty());
        // The rest of what a start is told is as it was.
        let mut plain = p.cfg.installs[0].clone();
        plain.libraries.clear();
        p.cfg.installs[0] = plain;
        assert!(!p.env(0, &[]).contains_key("LARP_DLSS_PATH"));
    }

    #[test]
    fn sharing_wins_over_a_copy_beside_the_exe_which_counts_again_afterwards() {
        let mut p = pc(&[("one", "larp-more-better")]);
        let mine = p.t.path().join("mine");
        write(&mine.join("nvngx_dlss.dll"), "mine");
        let i = &mut p.cfg.installs[0];
        i.dlss_path = mine.display().to_string();
        i.file_copy.insert("DLSS".into(), "dlss".into());
        let copies = |p: &Pc| {
            let mut i = p.cfg.installs[0].clone();
            effective(&p.root, &p.cfg, &p.kinds.kinds["larp-more-better"], &mut i);
            let rt = runtimes();
            crate::setup::copies_for(&i, &p.root, rt.components.iter().find(|c| c.id == "DLSS").unwrap()).0.len()
        };
        assert_eq!((p.env(0, &[])["LARP_DLSS_PATH"].clone(), copies(&p)), (mine.display().to_string(), 1));
        p.share(true);
        assert!(p.env(0, &[])["LARP_DLSS_PATH"].ends_with("dlss\\310.9.16"));
        assert_eq!(copies(&p), 0);
        p.share(false);
        assert_eq!((p.env(0, &[])["LARP_DLSS_PATH"].clone(), copies(&p)), (mine.display().to_string(), 1));
    }

    /// larp-more-better 0.8.1 made 83,655 of its 94,943 pipelines again once it got the file.
    #[test]
    fn a_layer_with_a_cache_made_without_direct3d_gets_it_only_when_it_is_picked() {
        let mut p = pc(&[("used", "larp-more-better"), ("new", "larp-more-better")]);
        let cache = p.t.path().join("cache");
        write(&cache.join("pipelines").join("x.bin"), "x");
        p.cfg.installs[0].cache_dir = cache.display().to_string();
        assert!(layer_view(&p.root, &p.cfg, &p.kinds, &p.cfg.installs[0]).iter().any(|l| l.id == "d3d12" && l.adds));
        p.share(true);
        assert!(!p.sdk("used").exists() && p.sdk("new").is_file());
        let v = view(&p.root, &p.cfg, &p.kinds, Look::Changed);
        assert_eq!(v.layers[0].shared, v.layers[0].of);
        assert_eq!(v.layers[0].of + 1, v.layers[1].of);
        assert!(p.place(0).is_empty() && !p.sdk("used").exists());
        share(&p.root, &mut p.cfg, &p.kinds, &["used".into()], &["d3d12".into()], true).unwrap();
        assert!(p.sdk("used").is_file());
    }

    /// VODKA 0.8.1 ends with 0x887E0003 when the file is missing: its cache can't come from such a start.
    #[test]
    fn a_layer_that_cannot_start_without_direct3d_always_gets_it() {
        let mut p = pc(&[("moved", "vodka")]);
        let cache = p.t.path().join("cache");
        write(&cache.join("pipelines").join("x.bin"), "x");
        p.cfg.installs[0].cache_dir = cache.display().to_string();
        assert!(!p.sdk("moved").exists());
        assert!(layer_view(&p.root, &p.cfg, &p.kinds, &p.cfg.installs[0]).iter().any(|l| l.id == "d3d12" && !l.adds));
        p.share(true);
        assert!(p.sdk("moved").is_file());
    }

    #[test]
    fn a_changed_shared_file_is_caught_and_repaired() {
        let mut p = pc(&[("one", "vodka"), ("two", "vodka")]);
        p.share(true);
        assert!(p.env(0, &[]).contains_key("LARP_DLSS_PATH"));
        let f = p.base().join("dlss").join("310.9.16").join("nvngx_dlss.dll");
        write(&f, "something else");
        assert!(!p.env(0, &[]).contains_key("LARP_DLSS_PATH"), "a damaged library is not used");
        assert!(p.env(0, &[]).contains_key("LARP_FSR_PATH"), "the others are");
        let w = warnings(&p.root, &p.cfg, &p.kinds, &p.cfg.installs[0]);
        assert!(w.len() == 1 && w[0].contains("DLSS"), "{w:?}");
        // A good copy in a layer's own folder brings it back.
        write(&p.t.path().join("two").join("dlss").join("nvngx_dlss.dll"), "DLSS nvngx_dlss.dll");
        repair(&p.root, &p.cfg, "dlss", "310.9.16").unwrap();
        assert!(p.env(0, &[]).contains_key("LARP_DLSS_PATH"));
        assert!(warnings(&p.root, &p.cfg, &p.kinds, &p.cfg.installs[0]).is_empty());
        let bin: Vec<_> = fs::read_dir(p.root.root.join("_to_delete")).unwrap().flatten().collect();
        assert_eq!(bin.len(), 1, "the wrong file is kept");

        // A tool that writes into the linked file changes the shared one: caught as well, and
        // the layer's link follows the repaired file.
        write(&p.sdk("one"), "written over");
        let (state, _) = looked(&p.base(), catalog().iter().find(|l| l.version == "1.620.2").unwrap(), Look::Changed);
        assert_eq!(state, State::Damaged);
        write(&p.t.path().join("two").join("good").join("D3D12Core.dll"), "D3D12 D3D12Core.dll");
        repair(&p.root, &p.cfg, "d3d12", "1.620.2").unwrap();
        assert!(p.place(0).is_empty() && p.place(1).is_empty());
        for id in ["one", "two"] {
            assert_eq!(fs::read_to_string(p.sdk(id)).unwrap(), "D3D12 D3D12Core.dll");
        }
    }

    #[test]
    fn a_layers_own_different_file_stays_until_asked() {
        let mut p = pc(&[("one", "vodka")]);
        write(&p.sdk("one"), "its own build");
        assert_eq!(p.share(true).len(), 1);
        assert_eq!(fs::read_to_string(p.sdk("one")).unwrap(), "its own build");
        let v = layer_view(&p.root, &p.cfg, &p.kinds, &p.cfg.installs[0]);
        assert_eq!(v.iter().find(|l| l.id == "d3d12").unwrap().placed, Some(Put::Blocked));
        let i = p.cfg.installs[0].clone();
        replace(&p.root, &p.cfg, &p.kinds.kinds["vodka"], &i, "d3d12").unwrap();
        assert_eq!(fs::read_to_string(p.sdk("one")).unwrap(), "D3D12 D3D12Core.dll");
        assert!(fs::read_dir(p.root.root.join("_to_delete")).unwrap().count() == 1);

        // Sharing off: the layer keeps the file as one of its own.
        p.share(false);
        assert!(p.cfg.installs[0].libraries.is_empty());
        let src = p.base().join("d3d12").join("1.620.2").join("D3D12Core.dll");
        assert_ne!(file_id(&p.sdk("one")), file_id(&src));
        assert_eq!(fs::read_to_string(p.sdk("one")).unwrap(), "D3D12 D3D12Core.dll");
    }

    #[test]
    fn a_copy_is_replaced_when_the_shared_version_changes_but_not_when_someone_changed_it() {
        let t = tempfile::tempdir().unwrap();
        let (a, b, to) = (t.path().join("a"), t.path().join("b"), t.path().join("layer").join("f.dll"));
        write(&a, "one");
        write(&b, "two");
        // As on another drive: a copy, and the list says so.
        write(&to, "one");
        let mut l = Placed::default();
        l.files.insert(key(&to), PlacedFile { sha256: sha("one"), linked: false, ..Default::default() });
        assert_eq!(put_state(&l, &a, &sha("one"), &to), Put::Copied);
        assert_ne!(put(&mut l, "x", &b, &sha("two"), &to).unwrap(), Put::Blocked);
        assert_eq!(fs::read_to_string(&to).unwrap(), "two");
        fs::remove_file(&to).unwrap();
        write(&to, "mine");
        l.files.insert(key(&to), PlacedFile { sha256: sha("two"), linked: false, ..Default::default() });
        assert_eq!(put(&mut l, "x", &a, &sha("one"), &to).unwrap(), Put::Blocked);
        assert_eq!(fs::read_to_string(&to).unwrap(), "mine");
        // A copy that comes out wrong is not kept.
        assert!(copy_checked(&a, &t.path().join("c"), &sha("two")).is_err());
        assert!(!t.path().join("c").exists());
    }

    #[test]
    fn libraries_on_another_drive_are_copied_where_they_have_to_be_in_the_layer() {
        // The build folder is on the project's drive, which may not be the temp folder's.
        let other = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let mut p = pc(&[("one", "vodka")]);
        let crosses = fs::hard_link(p.t.path().join("one").join("x.exe"), other.path().join("x")).is_err();
        let to = other.path().join("libs");
        assert!(copy_to(&p.root, &p.base(), &to).unwrap() > 20);
        p.cfg.libraries_dir = to.display().to_string();
        assert!(p.share(true).is_empty());
        assert!(p.env(0, &[])["LARP_DLSS_PATH"].starts_with(&p.cfg.libraries_dir));
        assert_eq!(fs::read_to_string(p.sdk("one")).unwrap(), "D3D12 D3D12Core.dll");
        let v = layer_view(&p.root, &p.cfg, &p.kinds, &p.cfg.installs[0]);
        let want = if crosses { Put::Copied } else { Put::Linked };
        assert_eq!(v.iter().find(|l| l.id == "d3d12").unwrap().placed, Some(want));
    }

    #[test]
    fn each_type_gets_its_libraries_its_own_way() {
        let mut p = pc(&[("v", "vodka"), ("l", "larp-more-better"), ("d", "darner"), ("m", "mandy")]);
        p.share(true);
        let dll = p.base().join("mfg").join("1.7.3").join("MFGUnlocker.dll").display().to_string();
        // The MFG-Unlocker only with its option: over VODKA's own value, beside the switch elsewhere.
        assert!(!p.env(0, &[]).contains_key("LARP_MFG_UNLOCKER"));
        assert!(!p.env(1, &[]).contains_key("LARP_MFG_UNLOCKER_DLL"));
        assert_eq!(p.env(0, &[("mfg_unlocker", "on")])["LARP_MFG_UNLOCKER"], dll);
        let l = p.env(1, &[("mfg_unlocker", "on")]);
        assert_eq!((l["LARP_MFG_UNLOCKER"].as_str(), &l["LARP_MFG_UNLOCKER_DLL"]), ("1", &dll));
        // VODKA writes in the INT8 folder: one of its own, inside Vice Deck's folder.
        let int8 = PathBuf::from(&p.env(0, &[])["LARP_DLSS_INT8_DIR"]);
        assert!(int8.starts_with(p.root.root.join("layers").join("v")) && int8.join("dlssg_sm86/sr/nvngx_dlss.dll").is_file());
        // Darner reads DLSS from the Streamline folder, and FSR's folder by another name.
        let d = p.env(2, &[]);
        let both = PathBuf::from(&d["DARNER_STREAMLINE_DIR"]);
        assert!(both.join("nvngx_dlss.dll").is_file() && both.join("sl.interposer.dll").is_file());
        assert!(d["DARNER_FIDELITYFX_DIR"].ends_with("fsr\\2.4.0"));
        assert_eq!(fs::read_to_string(p.sdk("d")).unwrap(), "D3D12v614 D3D12Core.dll");
        assert!(p.env(3, &[]).contains_key("LEONIDA_DLSS_DIR"));
        assert!(!p.t.path().join("m").join("D3D12").exists());
        // A line of the layer's own still wins.
        p.cfg.installs[0].extra_env = vec!["LARP_DLSS_PATH=C:\\mine".into()];
        assert_eq!(p.env(0, &[])["LARP_DLSS_PATH"], "C:\\mine");
    }

    #[test]
    fn only_known_files_get_in_and_only_unused_libraries_go() {
        let mut p = pc(&[("one", "vodka")]);
        fs::remove_dir_all(p.base()).unwrap();
        let bad = p.t.path().join("one").join("nvngx_latewarp.dll");
        write(&bad, "a build nobody knows");
        // Its name doesn't matter, its content does; NVIDIA's development folder is passed by.
        let good = p.t.path().join("one").join("dlss").join("nvngx_dlss.dll");
        write(&good, "DLSS nvngx_dlss.dll");
        write(&p.t.path().join("one").join("development").join("nvngx_dlssd.dll"), "DLSSRR nvngx_dlssd.dll");
        let places = [(p.t.path().join("one"), 3)];
        let found = find_in(&p.base(), &places, None);
        assert_eq!(found.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["nvngx_dlss.dll"]);
        let r = add_files(&p.root, &p.base(), &[bad, good]).unwrap();
        assert_eq!((r.added.len(), r.refused), (1, vec!["nvngx_latewarp.dll".to_string()]));
        assert!(!p.base().join("framewarp").exists());

        fill(&p.base());
        p.share(true);
        let v = view(&p.root, &p.cfg, &p.kinds, Look::Changed);
        assert!(v.libraries.iter().all(|l| l.state == State::Ready));
        assert_eq!((v.layers[0].shared, v.layers[0].of), (v.layers[0].of, v.layers[0].of));
        // VODKA uses all but the one Darner is made for.
        let gone = remove_unused(&p.root, &p.cfg, &p.kinds).unwrap();
        assert!(gone.len() == 1 && gone[0].contains("1.614.1"), "{gone:?}");
        assert!(!p.base().join("d3d12").join("1.614.1").exists());
        assert_eq!(for_copy(&p.root, &p.cfg, &p.kinds, &["one".into()]).len(), catalog().len() - 1);
        assert!(for_copy(&p.root, &p.cfg, &p.kinds, &[]).is_empty());
    }

    #[test]
    fn files_are_only_put_inside_the_layers_folder() {
        let d = Path::new("D:\\layer");
        assert_eq!(place_dir("{exeDir}\\D3D12", d), Some(d.join("D3D12")));
        for bad in ["{exeDir}", "{exeDir}\\..\\x", "C:\\Windows", "{exeDir}\\C:\\x", "{gameDir}\\x"] {
            assert_eq!(place_dir(bad, d), None, "{bad}");
        }
    }

    #[test]
    fn every_library_a_type_names_is_in_the_real_list() {
        let libs = catalog();
        for (id, k) in &Kinds::built_in().kinds {
            for (name, l) in k.libraries.iter().filter(|(_, l)| !l.version.is_empty()) {
                assert!(wanted(&libs, name, l).is_some(), "{id}: {name} {}", l.version);
                assert!(l.with.iter().all(|w| k.libraries.contains_key(w)));
            }
        }
        for l in &libs {
            assert!(l.files().all(|(.., s)| s.len() == 64), "{} {}", l.id, l.version);
            assert!(l.parts.iter().any(|p| !p.extra));
        }
    }

    fn copy_of(p: &Pc, dest: &Path, ids: &[&str]) -> (Root, Config, Vec<Take>) {
        let ids: Vec<String> = ids.iter().map(|i| i.to_string()).collect();
        let shared = for_copy(&p.root, &p.cfg, &p.kinds, &ids);
        let req = crate::portable::Request {
            dest: dest.display().to_string(),
            layers: ids.iter().map(|id| crate::portable::LayerChoice { id: id.clone(), cache: "none".into() }).collect(),
            shared: shared.clone(),
            ..Default::default()
        };
        crate::portable::make(&p.root, &p.cfg, &req, &mut |_| {}).unwrap();
        let there = Root { exe_dir: dest.into(), root: dest.into(), portable: true };
        (there, read_json(&dest.join("config.json")).unwrap(), shared)
    }

    #[test]
    fn a_portable_copy_has_the_libraries_wherever_they_were_and_its_layers_use_them() {
        // In the portable folder, in app data (not portable), and in a folder that was picked.
        for case in ["portable", "app data", "picked"] {
            let mut p = pc(&[("one", "vodka"), ("two", "darner")]);
            if case == "app data" {
                p.root.portable = false;
                p.root.exe_dir = p.t.path().join("program");
            }
            if case == "picked" {
                p.cfg.libraries_dir = p.t.path().join("my libs").display().to_string();
                fill(&p.base());
                fs::remove_dir_all(default_dir(&p.root)).unwrap();
            }
            p.share(true);
            assert!(p.place(0).is_empty());
            let dest = p.t.path().join("copy");
            let (root, cfg, shared) = copy_of(&p, &dest, &["one"]);
            assert!(shared.iter().all(|s| s.ready && s.layers == ["one"]), "{case}");
            assert!(!dest.join("libraries").join("d3d12").join("1.614.1").exists(), "only what its layers use");
            assert_eq!(dir(&root, &cfg), dest.join("libraries"));

            // On the other PC: nothing of this one is left, and the folder has another path.
            let moved = p.t.path().join("other pc");
            fs::rename(&dest, &moved).unwrap();
            fs::remove_dir_all(p.base()).unwrap();
            let q = Pc { root: Root { exe_dir: moved.clone(), root: moved.clone(), portable: true }, cfg, kinds: p.kinds.clone(), t: p.t };
            let env = q.env(0, &[]);
            for v in ["LARP_DLSS_PATH", "LARP_FSR_PATH", "LARP_XESS_PATH"] {
                assert!(Path::new(&env[v]).starts_with(&moved), "{case}: {v}={}", env[v]);
                assert!(Path::new(&env[v]).exists(), "{case}: {v}={}", env[v]);
            }
            assert!(q.place(0).is_empty());
            // The file beside the exe is known as one Vice Deck put there: a later version replaces it.
            let sdk = q.root.resolve(&q.cfg.installs[0].exe).parent().unwrap().join("D3D12").join("D3D12Core.dll");
            let src = q.base().join("d3d12").join("1.620.2").join("D3D12Core.dll");
            assert_eq!(put_state(&read_placed(&q.root), &src, &sha("D3D12 D3D12Core.dll"), &sdk), Put::Copied, "{case}");
            let newer = q.t.path().join("newer.dll");
            write(&newer, "newer");
            assert_eq!(put_state(&read_placed(&q.root), &newer, &sha("newer"), &sdk), Put::Waiting, "{case}");
        }
    }

    #[test]
    fn a_portable_copy_leaves_a_wrong_library_behind_and_says_so() {
        let mut p = pc(&[("one", "vodka")]);
        p.share(true);
        let wrong = p.base().join("dlss").join("310.9.16").join("nvngx_dlss.dll");
        write(&wrong, "something else");
        let dest = p.t.path().join("copy");
        // A bad file from an earlier try is there already.
        let left = dest.join("libraries").join("fsr");
        let fsr = catalog().into_iter().find(|l| l.id == "fsr").unwrap();
        let (_, name, good) = fsr.files().next().unwrap();
        write(&left.join(&fsr.version).join(name), "half a file");
        let (_, _, shared) = copy_of(&p, &dest, &["one"]);
        assert!(shared.iter().any(|s| !s.ready));
        assert!(!dest.join("libraries").join("dlss").join("310.9.16").join("nvngx_dlss.dll").exists());
        assert_eq!(fs::read_to_string(&wrong).unwrap(), "something else", "nothing here changes");
        assert_eq!(sha256_file(&left.join(&fsr.version).join(name)).unwrap(), good);
    }

    /// Zac's VODKA run of 2026-12-22: DLSS 5 on, Frame Warp's file only in the shared folder.
    #[test]
    fn frame_warp_is_linked_into_the_folder_nvidia_looks_in() {
        let mut p = pc(&[("one", "vodka"), ("lmb", "larp-more-better")]);
        p.share(true);
        let src = p.base().join("framewarp").join("310.7").join("nvngx_latewarp.dll");
        write(&src, "MZ frame warp");
        let dlss5 = p.t.path().join("one").join("dlss5");
        write(&dlss5.join("nvngx_dlss.dll"), "MZ dlss");
        let run = |p: &Pc, n: usize, dlss: &Path| {
            let i = &p.cfg.installs[n];
            let env = vec![
                ("LARP_LATEWARP_PATH".to_string(), src.parent().unwrap().display().to_string()),
                ("LARP_DLSS_PATH".to_string(), dlss.display().to_string()),
            ];
            place_beside(&p.root, &p.kinds.kinds[&i.kind], i, &env)
        };
        let there = dlss5.join("nvngx_latewarp.dll");
        assert!(run(&p, 0, &dlss5).is_empty());
        assert!(there.is_file() && file_id(&there) == file_id(&src));
        assert!(run(&p, 0, &dlss5).is_empty(), "a second start changes nothing");
        // The shared file was replaced: the link follows.
        fs::remove_file(&src).unwrap();
        write(&src, "MZ a newer frame warp");
        assert!(run(&p, 0, &dlss5).is_empty());
        assert_eq!(fs::read_to_string(&there).unwrap(), "MZ a newer frame warp");
        // Somebody's own file stays; an empty one is said.
        let own = p.t.path().join("own");
        write(&own.join("nvngx_latewarp.dll"), "MZ their own");
        assert!(run(&p, 0, &own).is_empty());
        assert_eq!(fs::read_to_string(own.join("nvngx_latewarp.dll")).unwrap(), "MZ their own");
        let empty = p.t.path().join("empty");
        write(&empty.join("nvngx_latewarp.dll"), "\0\0\0\0");
        assert_eq!(run(&p, 0, &empty).len(), 1);
        assert_eq!(fs::read_to_string(empty.join("nvngx_latewarp.dll")).unwrap(), "\0\0\0\0");
        assert_eq!(p.kinds.kinds["tequila"].libraries["framewarp"].beside, "dlss", "Tequila is built on VODKA");
        // larp-more-better tells Streamline about the folder itself.
        let lmb = p.t.path().join("lmb-dlss");
        write(&lmb.join("nvngx_dlss.dll"), "MZ dlss");
        assert!(run(&p, 1, &lmb).is_empty() && !lmb.join("nvngx_latewarp.dll").exists());
    }

    /// Without the shared folder: the copy Get-FrameWarp.cmd puts in `dlss\\` beside the exe.
    #[test]
    fn frame_warp_beside_the_exe_reaches_dlss5_too() {
        let p = pc(&[("one", "vodka")]);
        let at = p.t.path().join("one");
        write(&at.join("dlss").join("nvngx_latewarp.dll"), "MZ frame warp");
        write(&at.join("dlss5").join("nvngx_dlss.dll"), "MZ dlss");
        let env = vec![("LARP_DLSS_PATH".to_string(), at.join("dlss5").display().to_string())];
        assert!(place_beside(&p.root, &p.kinds.kinds["vodka"], &p.cfg.installs[0], &env).is_empty());
        assert_eq!(fs::read_to_string(at.join("dlss5").join("nvngx_latewarp.dll")).unwrap(), "MZ frame warp");
    }
}
