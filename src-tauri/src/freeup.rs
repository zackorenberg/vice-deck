//! Free up space: library files in the layers' folders that are exact copies of a shared one and
//! that no layer reads any more. They go to the Recycle Bin, after the person saw the list.
//!
//! - Only a file of a library in `runtimes.json`, and only while its shared copy is whole. The
//!   SHA-256 of both is read again just before the file goes.
//! - Every layer that could read the file has to take that library from the shared folder. One
//!   that has it set by a line of its own, copies it beside the exe, or is of an unknown type
//!   keeps everything it has. So do the DLSS 5 folder and the mods.
//! - A file that has to be in the layer's folder (`place`) gives way to a link to the shared one.
//! - The folders stay, empty or not: a layer's settings may name them.
use crate::kinds::{Kind, Kinds};
use crate::libraries::{
    Lib, Look, R, S, State, all_shared, catalog, dir, effective, exe_dir, file_names, is_link, is_shared, key, kind_of, link_over, looked, place_dir,
    set_by, wanted, work,
};
use crate::store::{Config, Install, Root};
use crate::util::sha256_file;
use anyhow::{Result, bail};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Extra {
    pub path: String,
    pub library: String,
    pub label: String,
    pub bytes: u64,
    /// The layers whose folder it is in, or that have its folder chosen.
    pub layers: Vec<String>,
    /// It has to be there: a link to the shared file takes its place.
    pub link: bool,
    /// In a folder that was chosen for a layer and is in no layer's own: other programs may
    /// read it.
    pub outside: bool,
    #[serde(skip)]
    version: String,
    #[serde(skip)]
    name: String,
}

/// A layer that still reads its own copies.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Waiting {
    pub id: String,
    pub name: String,
    pub files: usize,
    pub bytes: u64,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub extras: Vec<Extra>,
    pub waiting: Vec<Waiting>,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Freed {
    pub files: usize,
    pub bytes: u64,
    /// Why a file stayed, one line each.
    pub left: Vec<String>,
}

/// The real folder, whatever links lead to it, written the usual way.
fn real(p: &Path) -> PathBuf {
    let Ok(r) = fs::canonicalize(p) else { return p.to_path_buf() };
    let s = r.display().to_string();
    match s.strip_prefix(r"\\?\UNC\") {
        Some(rest) => PathBuf::from(format!(r"\\{rest}")),
        None => PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s)),
    }
}

fn inside(p: &Path, d: &Path) -> bool {
    Path::new(&key(p)).starts_with(key(d))
}

fn same(a: &Path, b: &Path) -> bool {
    key(a) == key(b)
}

// ---------------------------------------------------------------------------------------------
// What each layer reads

struct Layer<'a> {
    inst: &'a Install,
    kind: Option<Kind>,
    dir: PathBuf,
    /// Folders chosen for its libraries; the shared ones win over them.
    chosen: Vec<PathBuf>,
    /// What it reads whatever is shared.
    held: Vec<PathBuf>,
    /// The libraries every start of it takes from the shared folder.
    given: BTreeSet<String>,
    /// Those it would, if they were shared with it.
    could: BTreeSet<String>,
}

#[derive(Debug, PartialEq)]
enum Need {
    No,
    /// The file has to be there, a link will do.
    Place,
    /// Until the layer uses the shared libraries.
    ForNow,
    Yes,
}

fn read_layer<'a>(root: &Root, cfg: &Config, kinds: &Kinds, libs: &[Lib], inst: &'a Install) -> Layer<'a> {
    let dir_as_set = exe_dir(root, inst);
    let set = |v: &str| !v.trim().is_empty();
    let chosen = [&inst.dlss_path, &inst.streamline_dir, &inst.sdl_path]
        .into_iter()
        .chain(inst.file_dirs.values())
        .filter(|d| set(d))
        .map(|d| real(&root.resolve(d)))
        .collect();
    let mut held = vec![real(&dir_as_set.join(crate::dlss5::DIR))];
    if set(&inst.dlss5_dir) {
        held.push(real(&root.resolve(&inst.dlss5_dir)));
    }
    held.extend(inst.file_copy.values().filter(|d| set(d)).map(|d| real(&dir_as_set.join(d.trim()))));
    // Any path in a line of the person's own.
    let env_ini = fs::read_to_string(dir_as_set.join("env.ini")).unwrap_or_default();
    let global = cfg.global_env.iter().filter(|g| g.on).map(|g| g.line.as_str());
    let lines = inst.extra_env.iter().chain(&inst.args).chain(inst.found_env.values()).chain(inst.options.values()).map(String::as_str);
    for line in lines.chain(global).chain(env_ini.lines()) {
        for v in line.split_once('=').map_or(line, |(_, v)| v).split(';') {
            let v = v.trim().trim_matches('"').replace("{exeDir}", &dir_as_set.display().to_string());
            if v.contains(['\\', '/']) {
                held.push(real(&dir_as_set.join(v)));
            }
        }
    }
    let kind = kind_of(root, kinds, inst);
    let (mut given, mut could) = (BTreeSet::new(), BTreeSet::new());
    if let Some(k) = &kind {
        let mut now = inst.clone();
        effective(root, cfg, k, &mut now);
        let can = all_shared(k);
        for (id, l) in &k.libraries {
            let Some(lib) = wanted(libs, id, l) else { continue };
            let fixed = k.fixed.keys().any(|f| l.env.iter().chain(&l.also_env).any(|v| v.eq_ignore_ascii_case(f)));
            let copied = lib.parts.iter().any(|p| inst.file_copy.get(&p.id).is_some_and(|c| set(c)));
            if fixed || copied || set_by(cfg, k, inst, &dir_as_set, l).is_some() {
                continue;
            }
            if !is_shared(inst, id) {
                if can.contains_key(id) {
                    could.insert(id.clone());
                }
            } else if now.shared.contains_key(id) || l.place.is_some() && looked(&dir(root, cfg), lib, Look::Changed).0 == State::Ready {
                given.insert(id.clone());
            }
        }
    }
    Layer { inst, kind, dir: real(&dir_as_set), chosen, held, given, could }
}

impl Layer<'_> {
    fn holds(&self, file: &Path) -> bool {
        self.held.iter().any(|h| {
            // A line that names the layer's own folder (or one above) means the files in it.
            if inside(&self.dir, h) { file.parent().is_some_and(|p| same(p, h)) } else { inside(file, h) }
        })
    }

    fn reaches(&self, file: &Path) -> bool {
        inside(file, &self.dir) || self.chosen.iter().any(|d| inside(file, d))
    }

    fn status(&self, id: &str) -> Need {
        match id {
            _ if self.given.contains(id) => Need::No,
            _ if self.could.contains(id) => Need::ForNow,
            _ => Need::Yes,
        }
    }

    /// Does this layer read `file`, a copy of `lib`'s?
    fn needs(&self, libs: &[Lib], lib: &Lib, file: &Path) -> Need {
        let (Some(k), Some(parent)) = (&self.kind, file.parent()) else { return Need::Yes };
        for (id, l) in &k.libraries {
            if l.place.as_deref().and_then(|p| place_dir(p, &self.dir)).is_some_and(|d| same(&d, parent)) {
                // The layer looks here itself: only the very file that is shared may give way.
                return match self.status(id) {
                    Need::No if *id == lib.id && l.version == lib.version => Need::Place,
                    Need::ForNow if *id == lib.id => Need::ForNow,
                    _ => Need::Yes,
                };
            }
            // A library read from the same folder as this one (Darner's Streamline and DLSS).
            if l.with.contains(&lib.id) && self.status(id) != Need::No {
                let there = libs.iter().filter(|x| x.id == *id).any(|x| x.files().any(|(_, n, _)| parent.join(n).is_file()));
                if there {
                    return self.status(id);
                }
            }
        }
        if k.libraries.contains_key(&lib.id) { self.status(&lib.id) } else { Need::Yes }
    }
}

// ---------------------------------------------------------------------------------------------
// The list

/// A layer's own big folders, build leftovers, and what is loaded by being there.
const SKIP: [&str; 12] = ["development", "cache", "data", "game", "mods", "players", "layers", "_to_delete", "deps", "build", "incremental", ".git"];

struct Walk<'a> {
    /// Vice Deck's folder, the libraries folder and the game: never looked in.
    keep_out: &'a [PathBuf],
    seen: BTreeSet<String>,
    files: Vec<PathBuf>,
}

impl Walk<'_> {
    fn go(&mut self, d: &Path, depth: u32) {
        // Another Vice Deck's libraries folder has the same files, and its own layers read them.
        if self.keep_out.iter().any(|k| same(k, d)) || d.join("library.json").is_file() {
            return;
        }
        for e in fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            // Never through a link: what is behind it belongs somewhere else.
            if is_link(&p) {
                continue;
            }
            if p.is_dir() {
                let name = e.file_name().to_string_lossy().to_lowercase();
                if depth > 0 && !SKIP.contains(&name.as_str()) {
                    self.go(&p, depth - 1);
                }
            } else if self.seen.insert(key(&p)) {
                self.files.push(p);
            }
        }
    }
}

pub fn plan(root: &Root, cfg: &Config, kinds: &Kinds) -> Plan {
    let libs = catalog();
    let base = dir(root, cfg);
    // Short file name → (library, name in it, shared file, SHA-256, bytes), for what is ready.
    let mut shared: BTreeMap<String, Vec<(&Lib, &str, PathBuf, &str, u64)>> = BTreeMap::new();
    for l in &libs {
        let (_, states) = looked(&base, l, Look::Changed);
        for (_, name, sha) in l.files() {
            let src = l.dir(&base).join(name);
            if let (true, Ok(m)) = (states.iter().any(|f| f.name == name && f.state == State::Ready), fs::metadata(&src)) {
                let short = name.rsplit('/').next().unwrap_or(name).to_lowercase();
                shared.entry(short).or_default().push((l, name, src, sha, m.len()));
            }
        }
    }
    if shared.is_empty() {
        return Plan::default();
    }
    let layers: Vec<Layer> = cfg.installs.iter().map(|i| read_layer(root, cfg, kinds, &libs, i)).collect();
    let mut keep_out = vec![real(&base), real(&root.root), real(&root.exe_dir)];
    if !cfg.game_dir.trim().is_empty() {
        keep_out.push(real(&root.resolve(&cfg.game_dir)));
    }
    let mut w = Walk { keep_out: &keep_out, seen: BTreeSet::new(), files: vec![] };
    for l in &layers {
        for (d, depth) in std::iter::once((&l.dir, 4)).chain(l.chosen.iter().map(|d| (d, 3))) {
            if d.ancestors().all(|a| !a.join("library.json").is_file()) && !inside(d, &keep_out[0]) {
                w.go(d, depth);
            }
        }
    }
    let mut out = Plan::default();
    for p in &w.files {
        let short = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        let Some(like) = shared.get(&short) else { continue };
        let size = fs::metadata(p).map_or(0, |m| m.len());
        if like.iter().all(|x| x.4 != size) || layers.iter().any(|l| l.holds(p)) {
            continue;
        }
        // One file with several names takes its room until the last one goes.
        let Some((id, 1)) = file_names(p) else { continue };
        let Ok(sha) = sha256_file(p) else { continue };
        let Some((lib, name, src, ..)) = like.iter().find(|x| x.3.eq_ignore_ascii_case(&sha)) else { continue };
        let near: Vec<&Layer> = layers.iter().filter(|l| l.reaches(p)).collect();
        let needs: Vec<Need> = near.iter().map(|l| l.needs(&libs, lib, p)).collect();
        if near.is_empty() || needs.contains(&Need::Yes) {
            continue;
        }
        if needs.contains(&Need::ForNow) {
            for (l, _) in near.iter().zip(&needs).filter(|(_, n)| **n == Need::ForNow) {
                match out.waiting.iter_mut().find(|x| x.id == l.inst.id) {
                    Some(x) => (x.files, x.bytes) = (x.files + 1, x.bytes + size),
                    None => out.waiting.push(Waiting { id: l.inst.id.clone(), name: l.inst.name.clone(), files: 1, bytes: size }),
                }
            }
            continue;
        }
        let link = needs.contains(&Need::Place);
        // A link can't cross drives, and a copy would free nothing.
        let drive = |id: &str| id.split('-').next().map(String::from);
        if link && file_names(src).is_none_or(|(s, _)| drive(&s) != drive(&id)) {
            continue;
        }
        out.extras.push(Extra {
            path: p.display().to_string(),
            library: lib.id.clone(),
            label: lib.label().into(),
            bytes: size,
            layers: near.iter().map(|l| l.inst.name.clone()).collect(),
            link,
            outside: !layers.iter().any(|l| inside(p, &l.dir)),
            version: lib.version.clone(),
            name: name.to_string(),
        });
    }
    out
}

/// Takes out the files of `paths` that are still on the list, each one with `away`.
pub fn free(root: &Root, cfg: &Config, kinds: &Kinds, paths: &[String], away: impl Fn(&Path) -> Result<()>) -> Result<Freed> {
    let libs = catalog();
    let base = dir(root, cfg);
    // Reading the shared files again first: the list is then made with what they are now.
    for l in libs.iter().filter(|l| l.dir(&base).is_dir()) {
        looked(&base, l, Look::All);
    }
    let now = plan(root, cfg, kinds);
    let mut out = Freed::default();
    for path in paths {
        let Some(x) = now.extras.iter().find(|x| x.path == *path) else {
            out.left.push(tr!("freeup.not_on_the_list", path = path));
            continue;
        };
        let p = Path::new(path);
        let lib = libs.iter().find(|l| l.id == x.library && l.version == x.version);
        let Some((lib, sha)) = lib.and_then(|l| Some((l, l.files().find(|f| f.1 == x.name)?.2))) else { continue };
        let src = lib.dir(&base).join(&x.name);
        let r = if x.link { link_over(root, &lib.id, &src, sha, p, &away) } else { away(p) };
        match r {
            Ok(()) => {
                crate::log(root, &format!("free up space: {path} to the Recycle Bin, {} is the same{}", src.display(), if x.link { " (linked)" } else { "" }));
                out.files += 1;
                out.bytes += x.bytes;
            }
            Err(e) => out.left.push(format!("{path}: {e:#}")),
        }
    }
    Ok(out)
}

#[tauri::command]
pub async fn freeup_view(st: S<'_>) -> R<Plan> {
    work(st, |st, cfg, kinds| Ok(plan(&st.root, &cfg, &kinds))).await
}

/// Moves these files of the list to the Recycle Bin, after the person said so.
#[tauri::command]
pub async fn freeup_move(st: S<'_>, paths: Vec<String>) -> R<Freed> {
    work(st, move |st, cfg, kinds| {
        crate::assert_quiet(st)?;
        crate::no_job(st)?;
        if paths.is_empty() {
            bail!(tr!("freeup.nothing_chosen"));
        }
        let _busy = st.busy.lock().unwrap();
        free(&st.root, &cfg, &kinds, &paths, |p| crate::recycle::recycle(p).map(drop))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::libraries::tests::{Pc, pc, write};

    /// Puts a layer's own copies beside its exe, right to the byte.
    fn own(p: &Pc, layer: &str, files: &[(&str, &str)]) {
        for (at, text) in files {
            write(&p.t.path().join(layer).join(at), text);
        }
    }
    const DLSS: (&str, &str) = ("dlss/nvngx_dlss.dll", "DLSS nvngx_dlss.dll");
    const FSR: (&str, &str) = ("fsr/amd_fidelityfx_loader_dx12.dll", "FSR amd_fidelityfx_loader_dx12.dll");
    const SDK: (&str, &str) = ("D3D12/D3D12Core.dll", "D3D12 D3D12Core.dll");

    fn list(p: &Pc) -> Plan {
        plan(&p.root, &p.cfg, &p.kinds)
    }
    /// The files on the list, from the layers' common folder on.
    fn names(p: &Pc) -> Vec<String> {
        let t = real(p.t.path());
        let mut v: Vec<String> = list(p).extras.iter().map(|x| Path::new(&x.path).strip_prefix(&t).unwrap().display().to_string().replace('\\', "/")).collect();
        v.sort();
        v
    }
    /// A pretend Recycle Bin.
    fn bin(p: &Pc) -> impl Fn(&Path) -> Result<()> {
        let b = p.t.path().join("bin");
        fs::create_dir_all(&b).unwrap();
        move |f| Ok(fs::rename(f, b.join(f.file_name().unwrap()))?)
    }
    fn take(p: &Pc, paths: &[String]) -> Freed {
        free(&p.root, &p.cfg, &p.kinds, paths, bin(p)).unwrap()
    }
    fn all(p: &Pc) -> Vec<String> {
        list(p).extras.into_iter().map(|x| x.path).collect()
    }

    #[test]
    fn a_layers_own_copies_are_offered_only_once_it_uses_the_shared_ones() {
        let mut p = pc(&[("one", "vodka")]);
        own(&p, "one", &[DLSS, FSR]);
        let l = list(&p);
        assert!(l.extras.is_empty());
        assert_eq!((l.waiting.len(), l.waiting[0].files, l.waiting[0].bytes), (1, 2, (DLSS.1.len() + FSR.1.len()) as u64));
        p.share(true);
        assert_eq!(names(&p), ["one/dlss/nvngx_dlss.dll", "one/fsr/amd_fidelityfx_loader_dx12.dll"]);
        assert!(list(&p).waiting.is_empty());

        // Only what was chosen goes, and the folder and the shared file stay.
        let dlss: Vec<String> = all(&p).into_iter().filter(|x| x.contains("nvngx")).collect();
        let r = take(&p, &dlss);
        assert_eq!((r.files, r.bytes, r.left.len()), (1, DLSS.1.len() as u64, 0));
        assert!(p.t.path().join("one").join("dlss").is_dir() && p.t.path().join("bin").join("nvngx_dlss.dll").is_file());
        assert!(p.base().join("dlss").join("310.9.16").join("nvngx_dlss.dll").is_file());
        assert_eq!(names(&p), ["one/fsr/amd_fidelityfx_loader_dx12.dll"]);
    }

    #[test]
    fn only_an_exact_copy_with_a_good_shared_one() {
        let mut p = pc(&[("one", "vodka")]);
        // The same size, other content; NVIDIA's development build; a cache; a mod.
        own(&p, "one", &[DLSS, ("dlss/nvngx_dlssd.dll", "DLSSRR nvngx_dlssX.dll"), ("dlss/development/nvngx_dlss.dll", DLSS.1), ("cache/nvngx_dlss.dll", DLSS.1), ("mods/nvngx_dlss.dll", DLSS.1)]);
        p.share(true);
        assert_eq!(names(&p), ["one/dlss/nvngx_dlss.dll"]);
        let was = all(&p);
        // The shared one is damaged after the list was shown, its size and date as before.
        let f = p.base().join("dlss").join("310.9.16").join("nvngx_dlss.dll");
        let date = fs::metadata(&f).unwrap().modified().unwrap();
        write(&f, "DLSS nvngx_dlsX.dll");
        fs::File::options().write(true).open(&f).unwrap().set_modified(date).unwrap();
        let r = take(&p, &was);
        assert_eq!((r.files, r.left.len()), (0, 1), "{r:?}");
        assert!(p.t.path().join("one").join(DLSS.0).is_file());
        assert!(names(&p).is_empty());
    }

    #[test]
    fn a_path_that_is_not_on_the_list_stays() {
        let mut p = pc(&[("one", "vodka")]);
        own(&p, "one", &[DLSS]);
        p.share(true);
        let exe = p.cfg.installs[0].exe.clone();
        let shared = p.base().join("dlss").join("310.9.16").join("nvngx_dlss.dll").display().to_string();
        let r = take(&p, &[exe.clone(), shared.clone()]);
        assert_eq!((r.files, r.left.len()), (0, 2));
        assert!(Path::new(&exe).is_file() && Path::new(&shared).is_file());
        // One that can't be moved is said, and the rest goes on.
        own(&p, "one", &[FSR]);
        let r = free(&p.root, &p.cfg, &p.kinds, &all(&p), |f| if f.ends_with("nvngx_dlss.dll") { bail!("no bin") } else { bin(&p)(f) }).unwrap();
        assert_eq!((r.files, r.left.len()), (1, 1));
        assert!(r.left[0].contains("no bin"));
    }

    #[test]
    fn a_file_another_layer_reads_stays() {
        let mut p = pc(&[("one", "vodka"), ("two", "larp-more-better")]);
        own(&p, "one", &[DLSS, FSR]);
        // The second layer has the first one's DLSS folder chosen.
        p.cfg.installs[1].dlss_path = p.t.path().join("one").join("dlss").display().to_string();
        p.share(true);
        assert_eq!(names(&p).len(), 2);
        p.cfg.installs[1].libraries.remove("dlss");
        assert_eq!(names(&p), ["one/fsr/amd_fidelityfx_loader_dx12.dll"]);
        let w = list(&p).waiting;
        assert!(w.len() == 1 && w[0].id == "two");
        // Of a type nobody knows: nothing it reaches is touched.
        p.cfg.installs[1].kind = "gone".into();
        assert_eq!(names(&p), ["one/fsr/amd_fidelityfx_loader_dx12.dll"]);
        assert!(list(&p).waiting.is_empty());
    }

    #[test]
    fn what_the_person_set_wins_over_the_shared_folder_and_stays() {
        let mut p = pc(&[("one", "vodka")]);
        own(&p, "one", &[DLSS, FSR, ("dlss5/nvngx_dlss.dll", DLSS.1)]);
        p.share(true);
        let both = names(&p);
        assert_eq!(both.len(), 2, "never the DLSS 5 folder: {both:?}");
        let i = p.cfg.installs[0].clone();
        let fsr = ["one/fsr/amd_fidelityfx_loader_dx12.dll"];
        // A line of its own, whatever it says; a line for every layer; its env.ini; a found one.
        p.cfg.installs[0].extra_env = vec!["LARP_DLSS_PATH=dlss".into()];
        assert_eq!(names(&p), fsr);
        p.cfg.installs[0] = i.clone();
        p.cfg.global_env = vec![crate::store::GlobalVar { line: "LARP_DLSS_PATH=C:\\x".into(), on: true }];
        assert_eq!(names(&p), fsr);
        p.cfg.global_env.clear();
        p.cfg.installs[0].found_env.insert("LARP_DLSS_PATH".into(), "C:\\x".into());
        assert_eq!(names(&p), fsr);
        p.cfg.installs[0] = i.clone();
        write(&p.t.path().join("one").join("env.ini"), "LARP_DLSS_PATH=dlss\n");
        assert_eq!(names(&p), fsr);
        fs::remove_file(p.t.path().join("one").join("env.ini")).unwrap();
        // A variable Vice Deck doesn't know that names the folder.
        p.cfg.installs[0].extra_env = vec![format!("LARP_OTHER={}", p.t.path().join("one").join("dlss").display())];
        assert_eq!(names(&p), fsr);
        // Copied beside the exe before each start.
        p.cfg.installs[0] = i;
        p.cfg.installs[0].file_copy.insert("DLSS".into(), "dlss".into());
        assert_eq!(names(&p), fsr);
    }

    #[cfg(windows)]
    #[test]
    fn a_file_that_has_to_be_there_becomes_a_link() {
        let mut p = pc(&[("one", "vodka"), ("d", "darner")]);
        own(&p, "one", &[SDK]);
        // Darner wants another version: this one is a different file to it.
        own(&p, "d", &[SDK]);
        p.share(true);
        assert_eq!(names(&p), ["one/D3D12/D3D12Core.dll"]);
        assert!(list(&p).extras[0].link);
        // It can't be moved: it is as it was, with nothing left beside it.
        let r = free(&p.root, &p.cfg, &p.kinds, &all(&p), |_| bail!("in use")).unwrap();
        assert_eq!((r.files, r.left.len()), (0, 1));
        assert_eq!(fs::read_dir(p.sdk("one").parent().unwrap()).unwrap().count(), 1);
        assert_eq!(names(&p).len(), 1);
        let r = take(&p, &all(&p));
        assert_eq!((r.files, r.left.len()), (1, 0));
        let src = p.base().join("d3d12").join("1.620.2").join("D3D12Core.dll");
        assert_eq!(file_names(&p.sdk("one")).unwrap().0, file_names(&src).unwrap().0);
        assert!(names(&p).is_empty(), "a link takes no room");
        // Sharing off: a real file of its own again.
        p.share(false);
        assert_ne!(file_names(&p.sdk("one")).unwrap().0, file_names(&src).unwrap().0);
        assert_eq!(fs::read_to_string(p.sdk("one")).unwrap(), SDK.1);
    }

    #[test]
    fn darners_dlss_in_its_streamline_folder_waits_for_streamline() {
        let mut p = pc(&[("d", "darner")]);
        own(&p, "d", &[("streamline/nvngx_dlss.dll", DLSS.1), ("streamline/sl.interposer.dll", "Streamline sl.interposer.dll")]);
        p.share(true);
        assert_eq!(names(&p).len(), 2);
        p.cfg.installs[0].libraries.remove("streamline");
        assert!(names(&p).is_empty());
        assert_eq!(list(&p).waiting[0].files, 2);
    }

    #[test]
    fn a_folder_outside_the_layers_is_marked_and_another_libraries_folder_is_left_alone() {
        let mut p = pc(&[("one", "vodka")]);
        own(&p, "tools", &[DLSS]);
        own(&p, "deck2", &[("libraries/fsr/2.4.0/amd_fidelityfx_loader_dx12.dll", FSR.1), ("libraries/library.json", "{}")]);
        p.cfg.installs[0].dlss_path = p.t.path().join("tools").join("dlss").display().to_string();
        p.cfg.installs[0].file_dirs.insert("FSR".into(), p.t.path().join("deck2").join("libraries").join("fsr").join("2.4.0").display().to_string());
        p.share(true);
        assert_eq!(names(&p), ["tools/dlss/nvngx_dlss.dll"]);
        assert!(list(&p).extras[0].outside);
        // The shared folder itself chosen for a layer.
        p.cfg.installs[0].dlss_path = p.base().join("dlss").join("310.9.16").display().to_string();
        assert!(names(&p).is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn links_are_not_followed_and_a_file_with_two_names_stays() {
        let mut p = pc(&[("one", "vodka")]);
        own(&p, "elsewhere", &[DLSS]);
        own(&p, "one", &[FSR]);
        let ok = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(p.t.path().join("one").join("dlss")).arg(p.t.path().join("elsewhere").join("dlss")).output().unwrap();
        assert!(ok.status.success());
        let f = p.t.path().join("one").join(FSR.0);
        fs::hard_link(&f, p.t.path().join("second-name.dll")).unwrap();
        p.share(true);
        assert!(names(&p).is_empty());
        fs::remove_file(p.t.path().join("second-name.dll")).unwrap();
        assert_eq!(names(&p), ["one/fsr/amd_fidelityfx_loader_dx12.dll"]);
        // The junction chosen as the layer's folder leads to the real one, outside the layer.
        p.cfg.installs[0].dlss_path = p.t.path().join("one").join("dlss").display().to_string();
        assert_eq!(names(&p), ["elsewhere/dlss/nvngx_dlss.dll", "one/fsr/amd_fidelityfx_loader_dx12.dll"]);
    }
}
