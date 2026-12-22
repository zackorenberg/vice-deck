//! Find layer installs inside a folder and fill in every path that can be found.
//!
//! Where a layer keeps its exe and its files comes from its type (`detect.exeFolders`, and `look`
//! on its paths and libraries), so another layout is a changed type file. The ones the built-in
//! types know:
//! - source build: `<repo>\target\release\<exe>`, also `target\<triple>\release`, `target\dist\dist`
//!   and `dist`, with shaders in `<repo>\target\shader-replace`;
//! - release download: the exe at the top of its folder or in `bin\`, its files beside the exe;
//! - portable export (`export-portable.cmd`), inside the repo (`<repo>\portable`) or anywhere.
//!
//! The env script is read first (its `set "NAME=value"` lines, with `%~dp0` and earlier variables
//! expanded); what it doesn't name is looked for on disk.
use crate::cmdvars::{self, NotRead, Offer};
use crate::kinds::{Kind, Kinds};
use crate::recognise::{Recognised, exe_names, folder_names, recognise};
use crate::store::Install;
use crate::util::under_larp_root;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detected {
    pub install: Install,
    /// One line per field: where its value came from.
    pub found: Vec<String>,
    /// Fields that are still empty or need a look.
    pub check: Vec<String>,
    /// The game folder the env script names, if any.
    pub game_dir: Option<String>,
    /// build, portable or release
    pub layout: String,
    /// Other types this could be, when its files don't settle it (`install.kind` is the likeliest,
    /// or empty when none fits well enough).
    pub maybe: Vec<String>,
    /// What the layer's .cmd files set, its settings script first.
    pub vars: Vec<Offer>,
    /// Lines of those files that couldn't be understood.
    pub unread: Vec<NotRead>,
    /// Already in the launcher's list of installs.
    pub known: bool,
}

/// Folders never worth walking into (cargo output, caches, data, VCS, front ends).
const SKIP: [&str; 16] = [
    "deps",
    "build",
    "incremental",
    "examples",
    ".fingerprint",
    "debug",
    ".git",
    "node_modules",
    "cache",
    "data",
    "_to_delete",
    "streamline",
    "dlss",
    "d3d12",
    "shader-replace",
    "src",
];

/// The skipped names some type keeps its exe under (`build/engine/*`).
fn needed_folders(kinds: &Kinds) -> BTreeSet<String> {
    kinds
        .kinds
        .values()
        .flat_map(|k| &k.detect.exe_folders)
        .filter_map(|p| p.split(['/', '\\']).next())
        .map(str::to_lowercase)
        .filter(|n| SKIP.contains(&n.as_str()))
        .collect()
}

fn find_exes(dir: &Path, depth: usize, names: &BTreeSet<String>, needed: &BTreeSet<String>, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut subdirs = vec![];
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_lowercase();
        if p.is_dir() {
            // `d3d12\` is the Agility SDK's folder beside an exe, except in a mandy checkout,
            // where it is the runtime's own source tree (`d3d12\Cargo.toml`).
            // A name in cargo's own output (`target\release\build`) is still only that.
            let in_target = || dir.components().any(|c| c.as_os_str().eq_ignore_ascii_case("target"));
            let walk = !SKIP.contains(&name.as_str())
                || (needed.contains(&name) && !in_target())
                || (name == "d3d12" && p.join("Cargo.toml").is_file());
            if depth > 0 && walk && !name.ends_with("-cache") {
                subdirs.push(p);
            }
        } else if names.contains(&name) {
            out.push(p);
        }
    }
    subdirs.sort();
    for d in subdirs {
        find_exes(&d, depth - 1, names, needed, out);
    }
}

fn norm(p: &Path) -> String {
    // `a\b\..\c` → `a\c` without touching the disk (canonicalize would add \\?\).
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other),
        }
    }
    out.display().to_string()
}

fn has(dir: &Path, file: &str) -> bool {
    dir.join(file).is_file()
}

/// The layer's folder: `exe_dir`, less the longest of `patterns` (`bin`, `target/*`) it ends with.
fn layer_dir<'a>(exe_dir: &Path, patterns: impl IntoIterator<Item = &'a String>) -> PathBuf {
    let names: Vec<String> = exe_dir.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect();
    let fits = |p: &str| -> Option<usize> {
        let want: Vec<String> = p.split(['/', '\\']).filter(|x| !x.is_empty()).map(str::to_lowercase).collect();
        let tail = &names[names.len().checked_sub(want.len())?..];
        tail.iter().zip(&want).all(|(n, w)| w == "*" || n == w).then_some(want.len())
    };
    let mut up: Vec<usize> = patterns.into_iter().filter_map(|p| fits(p)).collect();
    up.sort();
    // Never a whole drive.
    up.iter()
        .rev()
        .filter_map(|n| exe_dir.ancestors().nth(*n))
        .find(|d| d.file_name().is_some())
        .unwrap_or(exe_dir)
        .to_path_buf()
}

/// A `look` entry of a layer type as a path.
fn looked(entry: &str, layer: &Path, exe_dir: &Path) -> PathBuf {
    let (base, rest) = match (entry.strip_prefix("{layerDir}"), entry.strip_prefix("{exeDir}")) {
        (Some(r), _) => (layer, r),
        (_, Some(r)) => (exe_dir, r),
        _ => (exe_dir, entry),
    };
    rest.split(['/', '\\']).filter(|p| !p.is_empty()).fold(base.to_path_buf(), |p, x| p.join(x))
}

/// Settings the launcher sets itself (per player or from the install fields), after the prefix.
const MANAGED: [&str; 10] = [
    "GAME_DIR",
    "GAME_EXE",
    "CACHE_DIR",
    "DATA_DIR",
    "MNK_BINDINGS",
    "SHADER_REPLACE",
    "DLSS_PATH",
    "STREAMLINE_DIR",
    "SDL_PATH",
    "CONSOLE_ARG",
];

pub fn detect_exe(kinds: &Kinds, exe: &Path) -> Detected {
    let exe_dir = exe.parent().unwrap_or(Path::new(".")).to_path_buf();
    // The layer's own folder, by what the types with this exe name say about where the exe is.
    let exe_name = exe.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let named = kinds.kinds.values().filter(|k| k.detect.exe_names.iter().any(|n| n.to_lowercase() == exe_name));
    let first = layer_dir(&exe_dir, named.flat_map(|k| &k.detect.exe_folders));
    let Recognised { kind, maybe } = recognise(kinds, exe, &[&first, &exe_dir]);
    let by_type = kinds.kinds.get(&kind).map(|k| layer_dir(&exe_dir, &k.detect.exe_folders)).unwrap_or(first);
    // An export made inside a checkout is part of it, but has files of its own.
    let exported = exe_dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("portable"))
        && exe_dir.parent().is_some_and(|p| p.join(".larp-root").exists());
    let repo = if exported { exe_dir.parent().unwrap().to_path_buf() } else { by_type };
    let in_target = exe_dir
        .strip_prefix(&repo)
        .is_ok_and(|p| p.components().any(|c| c.as_os_str().eq_ignore_ascii_case("target")));
    let base = repo.file_name().unwrap_or_default().to_string_lossy().into_owned();
    // As its version needs it: an older one can have other variable names.
    let of_kind: Kind = kinds
        .for_version(&kind, crate::caps::version_of(exe, &base))
        .unwrap_or_default();
    // The env script goes by the type's name, the exe's or the prefix's.
    let stem = exe.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    let mut script_names: Vec<String> = vec![];
    for n in [kind.to_lowercase(), stem.clone(), of_kind.prefix().to_lowercase()] {
        let n = format!("{n}-env.cmd");
        if !script_names.contains(&n) {
            script_names.push(n);
        }
    }
    let of_its_own = script_names.clone();
    script_names.extend(of_kind.detect.settings_scripts.iter().cloned());
    let layout = if in_target {
        "build"
    } else if of_its_own.iter().any(|n| has(&exe_dir, n)) || exe_dir.join("cache").is_dir() {
        "portable"
    } else {
        "release"
    };
    let mut found = vec![];
    let mut check = vec![];
    if kind.is_empty() && !maybe.is_empty() {
        check.push(tr!("detect.type_not_certain", names = labels(kinds, &maybe)));
    } else if !maybe.is_empty() {
        check.push(tr!("detect.type_could_also_be", names = labels(kinds, &maybe)));
    }
    let pre = of_kind.prefix();
    let v = |name: &str| format!("{pre}_{name}");
    let folder = |role: &str, usual: &str| of_kind.path_env(role).map_or_else(|| v(usual), String::from);
    let library = |id: &str, usual: &str| of_kind.library_env(id).map_or_else(|| v(usual), String::from);
    let (game_var, cache_var) = (folder("game", "GAME_DIR"), folder("cache", "CACHE_DIR"));
    let shaders_var = folder("shaderReplace", "SHADER_REPLACE");
    let (dlss_var, streamline_var) = (library("dlss", "DLSS_PATH"), library("streamline", "STREAMLINE_DIR"));
    let sdl_var = library("sdl3", "SDL_PATH");
    // Those have fields of their own, or the launcher sets them at each start.
    let mut own_vars = vec![&game_var, &cache_var, &shaders_var, &dlss_var, &streamline_var, &sdl_var];
    own_vars.extend(of_kind.paths.iter().filter(|(role, _)| *role != "mods").map(|(_, p)| &p.env));

    // The env script beside the exe (portable) or at the repo's top (build).
    // The repo's script describes its build; a portable folder has its own.
    let mut scripts: Vec<PathBuf> = script_names.iter().map(|n| exe_dir.join(n)).collect();
    if !exported && repo != exe_dir {
        scripts.extend(script_names.iter().map(|n| repo.join(n)));
    }
    let script = scripts.into_iter().find(|p| p.is_file());
    let settings = script.as_deref().map(|p| cmdvars::read(p, &BTreeMap::new())).unwrap_or_default();
    let env = &settings.vars;
    let script_name = script
        .as_ref()
        .map(|s| s.file_name().unwrap().to_string_lossy().into_owned())
        .unwrap_or_default();
    let from_env = |var: &str, found: &mut Vec<String>, label: &str| -> Option<String> {
        let v = env.get(var)?.trim().to_string();
        if v.is_empty() || !Path::new(&v).exists() {
            return None;
        }
        found.push(tr!(
            "detect.in",
            label = label,
            var = var,
            script_name = script_name
        ));
        Some(norm(Path::new(&v)))
    };
    let first_dir = |cands: Vec<PathBuf>, test: &dyn Fn(&Path) -> bool| -> Option<String> {
        cands
            .into_iter()
            .find(|p| p.is_dir() && test(p))
            .map(|p| norm(&p))
    };

    let at = |look: &[String]| -> Vec<PathBuf> { look.iter().map(|l| looked(l, &repo, &exe_dir)).collect() };
    let role = |name: &str| of_kind.paths.get(name).map(|p| at(&p.look)).unwrap_or_default();
    // Where a library is, and the file that shows it is there.
    let held = |id: &str| of_kind.libraries.get(id).map(|l| (at(&l.look), l.look_for.clone())).unwrap_or_default();
    let holds = |p: &Path, file: &str| !file.is_empty() && has(p, file);

    let shader_replace = from_env(&shaders_var, &mut found, tr!("detect.shader_replace")).or_else(|| {
        let r = first_dir(role("shaderReplace"), &|p| fs::read_dir(p).is_ok_and(|mut r| r.next().is_some()));
        if r.is_some() {
            found.push(tr!("detect.shader_replace_found_on_disk").to_string());
        }
        r
    });
    let streamline = from_env(&streamline_var, &mut found, tr!("detect.streamline")).or_else(|| {
        let (dirs, file) = held("streamline");
        let r = first_dir(dirs, &|p| holds(p, &file))?;
        found.push(if r == norm(&exe_dir.join("streamline")) {
            tr!("detect.streamline_streamline_beside_the_exe").to_string()
        } else {
            tr!("detect.found_at", label = tr!("detect.streamline"), d = r)
        });
        Some(r)
    });
    let dlss = from_env(&dlss_var, &mut found, "DLSS").or_else(|| {
        let (mut dirs, file) = held("dlss");
        // A DLSS SDK unpacked next to the layers (dlss-310.9.16\bin\x64).
        let beside = repo.parent().and_then(|p| fs::read_dir(p).ok());
        let mut sdks: Vec<PathBuf> = beside
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().to_lowercase().starts_with("dlss"))
            .map(|e| e.path())
            .collect();
        sdks.sort();
        for s in sdks.into_iter().rev() {
            dirs.push(s.join("bin").join("x64"));
            dirs.push(s);
        }
        let r = first_dir(dirs, &|p| holds(p, &file));
        if let Some(d) = &r {
            found.push(tr!("detect.dlss_found_on_disk", d = d));
        }
        r
    });
    let sdl = from_env(&sdl_var, &mut found, "SDL").or_else(|| {
        let (dirs, file) = held("sdl3");
        let r = first_dir(dirs, &|p| holds(p, &file))?;
        found.push(if r == norm(&exe_dir) {
            tr!("detect.sdl_sdl3_dll_beside_the_exe").to_string()
        } else {
            tr!("detect.found_at", label = "SDL", d = r)
        });
        Some(r)
    });
    // The cache: the script's, else cache\ beside the exe, else <repo>-cache next to the repo.
    // Inside a .larp-root tree is refused only by a source build; elsewhere it's just noted.
    let source = crate::run::is_source_build(exe);
    let env_cache = from_env(&cache_var, &mut found, tr!("detect.cache"));
    let env_cache = match env_cache {
        Some(c) if under_larp_root(Path::new(&c)).is_some() && !source => {
            check.push(tr!("detect.cache_is_inside_a_folder_holding", c = c));
            Some(c)
        }
        Some(c) if under_larp_root(Path::new(&c)).is_some() => {
            found.pop();
            check.push(tr!(
                "detect.cache_names_inside_a_folder_holding",
                script_name = script_name,
                c = c
            ));
            None
        }
        other => other,
    };
    let cache = env_cache.or_else(|| {
        let refused = |p: &Path| source && under_larp_root(p).is_some();
        if let Some(own) = role("cache").into_iter().find(|p| p.is_dir() && !refused(p)) {
            let beside = own == exe_dir.join("cache");
            let d = norm(&own);
            found.push(if beside {
                tr!("detect.cache_cache_beside_the_exe").to_string()
            } else {
                tr!("detect.found_at", label = tr!("detect.cache"), d = d)
            });
            if under_larp_root(&own).is_some() {
                check.push(if beside {
                    tr!("detect.cache_cache_beside_the_exe_is").to_string()
                } else {
                    tr!("detect.cache_is_inside_a_folder_holding", c = d)
                });
            }
            return Some(d);
        }
        let sib = repo.with_file_name(format!(
            "{}-cache",
            repo.file_name().unwrap_or_default().to_string_lossy()
        ));
        // One the script names is made by the layer: it is what the script would have used.
        let named = env.get(&cache_var).map(PathBuf::from).filter(|p| p.is_absolute() && p.parent().is_some_and(Path::is_dir) && !refused(p));
        if sib.is_dir() {
            found.push(tr!("detect.cache_the_folder_named_install_cache").to_string());
        } else {
            check.push(tr!(
                "detect.cache_none_found_is_suggested_the",
                a0 = named.as_ref().unwrap_or(&sib).display()
            ));
            return Some(norm(&named.unwrap_or(sib)));
        }
        Some(norm(&sib))
    });
    let console = [format!("{}_CONSOLE_ARG", stem.to_ascii_uppercase()), v("CONSOLE_ARG")]
        .iter()
        .find_map(|k| env.get(k))
        .map(|v| {
            if v.contains("series-s") {
                "series-s"
            } else if v.contains("series-x") {
                "series-x"
            } else {
                ""
            }
        })
        .unwrap_or("")
        .to_string();
    if !console.is_empty() {
        found.push(tr!(
            "detect.console_from",
            console = console,
            script_name = script_name
        ));
    }
    // Options of this layer that a script can set: not the ones Vice Deck sets itself.
    let is_option = |name: &str| {
        let u = name.to_ascii_uppercase();
        let ours = of_kind
            .prefixes
            .iter()
            .map(String::as_str)
            .chain(["LARP", stem.as_str()])
            .find_map(|p| u.strip_prefix(&format!("{}_", p.to_ascii_uppercase())).map(str::to_string));
        ours.is_some_and(|rest| !MANAGED.contains(&rest.as_str())) && !own_vars.iter().any(|o| o.eq_ignore_ascii_case(name))
    };
    // A library's folder that isn't there: kept, the line would win over the shared library.
    let library_vars: Vec<&String> = of_kind.libraries.values().flat_map(|l| l.env.iter().chain(&l.also_env)).collect();
    let not_there = |name: &str, value: &str| {
        library_vars.iter().any(|v| v.eq_ignore_ascii_case(name)) && Path::new(value).is_absolute() && !Path::new(value).exists()
    };
    let (mut vars, mut unread) = (vec![], vec![]);
    let mut others = BTreeMap::new();
    let mut files: Vec<PathBuf> = script.iter().cloned().collect();
    files.extend(cmdvars::scripts_in(&exe_dir));
    if !exported && repo != exe_dir {
        files.extend(cmdvars::scripts_in(&repo));
    }
    for (at, f) in files.iter().enumerate() {
        if files[..at].contains(f) {
            continue;
        }
        let on = script.as_ref() == Some(f);
        let read = if on { settings.clone() } else { cmdvars::read(f, env) };
        let file = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
        for (name, value) in read.vars {
            // A preload script's switch would make every start a preload.
            let preloads = || of_kind.preload.iter().flat_map(|p| p.env.keys()).any(|k| k.eq_ignore_ascii_case(&name));
            if !on && preloads() || not_there(&name, &value) {
                continue;
            }
            if is_option(&name) {
                if !vars.iter().any(|v: &Offer| v.name.eq_ignore_ascii_case(&name) && v.value == value) {
                    vars.push(Offer { name, value, file: file.clone(), on });
                }
            } else {
                others.entry(name).or_insert(value);
            }
        }
        let odd = read.unread.into_iter().filter(|u| is_option(&u.name));
        unread.extend(odd.map(|u| NotRead { file: file.clone(), line: u.line, text: u.text }));
        // A line that sets two of them is one line to look at.
        unread.dedup();
    }
    let extra_env: Vec<String> = vars.iter().filter(|v| v.on).map(|v| format!("{}={}", v.name, v.value)).collect();
    if !extra_env.is_empty() {
        found.push(tr!(
            "detect.extra_environment_setting_from",
            len = extra_env.len(),
            script_name = script_name
        ));
    }
    if of_kind.needs_shader_replace(in_target) && shader_replace.is_none() {
        check.push(tr!("detect.shader_replace_not_found_build_the").to_string());
    }
    if streamline.is_none() {
        check.push(tr!("detect.streamline_not_found_only_needed_for").to_string());
    }
    let game_dir = env
        .get(&game_var)
        .filter(|g| Path::new(g).join("game_scarlett_master.exe").is_file())
        .map(|g| norm(Path::new(g)))
        .or_else(|| {
            // A layer's own launcher and portable exports remember it in a file.
            role("game").into_iter().find_map(|p| {
                let dir = if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("txt")) {
                    crate::util::read_text(&p).ok()?.trim().trim_matches('"').to_string()
                } else {
                    norm(&p)
                };
                has(Path::new(&dir), "game_scarlett_master.exe").then_some(dir)
            })
        })
        .or_else(|| {
            let g = norm(Path::new(others.get(&game_var)?));
            has(Path::new(&g), "game_scarlett_master.exe").then_some(g)
        });

    let mut name = base.replace("-v", " v");
    // The type's name as it is written: `vodka v0.8.0` → `VODKA v0.8.0`.
    for f in of_kind.detect.folder_names.iter().filter(|f| f.eq_ignore_ascii_case(&of_kind.label)) {
        name = name.replace(f.as_str(), &of_kind.label);
    }
    if exported {
        name.push_str(" (portable)");
    }
    Detected {
        install: Install {
            name,
            kind,
            exe: exe.display().to_string(),
            cache_dir: cache.unwrap_or_default(),
            shader_replace: shader_replace.unwrap_or_default(),
            dlss_path: dlss.unwrap_or_default(),
            streamline_dir: streamline.unwrap_or_default(),
            sdl_path: sdl.unwrap_or_default(),
            console,
            extra_env,
            ..Default::default()
        },
        found,
        check,
        game_dir,
        layout: layout.into(),
        maybe,
        vars,
        unread,
        known: false,
    }
}

fn labels(kinds: &Kinds, ids: &[String]) -> String {
    ids.iter()
        .map(|i| kinds.kinds.get(i).map_or(i.as_str(), |k| k.label.as_str()))
        .collect::<Vec<_>>()
        .join(", ")
}

fn same_file(a: &Path, b: &Path) -> bool {
    let len = |p: &Path| fs::metadata(p).map(|m| m.len()).ok();
    len(a) == len(b)
        && matches!((crate::util::sha256_file(a), crate::util::sha256_file(b)), (Ok(x), Ok(y)) if x == y)
}

/// Leaves out an exe that is there again under a later name of its type (a build keeps its first
/// name, `bogdy.exe`, beside the finished `victory-suspect.exe`).
fn without_copies(kinds: &Kinds, found: Vec<Detected>) -> Vec<Detected> {
    let rank = |d: &Detected| {
        let exe = Path::new(&d.install.exe).file_name()?.to_string_lossy().to_lowercase();
        let names = &kinds.kinds.get(&d.install.kind)?.detect.exe_names;
        names.iter().position(|n| n.to_lowercase() == exe)
    };
    let copy = |d: &Detected| {
        rank(d).is_some_and(|at| {
            found.iter().any(|o| {
                o.install.kind == d.install.kind
                    && rank(o).is_some_and(|first| first < at)
                    && same_file(Path::new(&o.install.exe), Path::new(&d.install.exe))
            })
        })
    };
    let keep: Vec<bool> = found.iter().map(|d| !copy(d)).collect();
    found.into_iter().zip(keep).filter_map(|(d, k)| k.then_some(d)).collect()
}

/// Every install inside `folder` (searching four levels down).
pub fn detect(kinds: &Kinds, folder: &Path) -> Vec<Detected> {
    let mut exes = vec![];
    // The folder itself may be target\release or the exe's folder.
    find_exes(folder, 4, &exe_names(kinds), &needed_folders(kinds), &mut exes);
    without_copies(kinds, exes.iter().map(|exe| detect_exe(kinds, exe)).collect())
}

/// The folders "Find installs next to the launcher" looks in: every folder whose name starts with
/// one of the types' folder names (`larp*`, `vodka*`...)
/// inside the launcher's own folder and beside it, and with `wider` also one level further up.
pub fn candidate_dirs(kinds: &Kinds, exe_dir: &Path, wider: bool) -> Vec<PathBuf> {
    let starts = folder_names(kinds);
    let mut bases = vec![exe_dir.to_path_buf()];
    bases.extend(
        exe_dir
            .ancestors()
            .skip(1)
            .take(if wider { 2 } else { 1 })
            .map(Path::to_path_buf),
    );
    let mut out: Vec<PathBuf> = vec![];
    for base in bases {
        let Ok(rd) = fs::read_dir(&base) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = rd
            .flatten()
            .map(|d| d.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        for d in dirs {
            let n = d
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            if starts.iter().any(|s| n.starts_with(s.as_str())) && !out.contains(&d) {
                out.push(d);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_beside_the_launcher_and_one_level_up() {
        let t = tempfile::tempdir().unwrap();
        // t\GTAVI\{vodka-0.7.0, project\launcher, project\larp-1.3}, todka-old
        let top = t.path();
        let gtavi = top.join("GTAVI");
        let launcher = gtavi.join("project").join("launcher");
        for d in [
            gtavi.join("vodka-0.7.0"),
            launcher.clone(),
            gtavi.join("project").join("larp-1.3"),
            launcher.join("vodka-inside"),
            top.join("vodka-old"),
            gtavi.join("project").join("other"),
        ] {
            fs::create_dir_all(d).unwrap();
        }
        let names = |v: Vec<PathBuf>| {
            v.iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(candidate_dirs(&Kinds::built_in(), &launcher, false)),
            ["vodka-inside", "larp-1.3"]
        );
        assert_eq!(
            names(candidate_dirs(&Kinds::built_in(), &launcher, true)),
            ["vodka-inside", "larp-1.3", "vodka-0.7.0"]
        );
    }

    #[test]
    fn layouts() {
        let t = tempfile::tempdir().unwrap();
        // A source build with an env script.
        let repo = t.path().join("vodka-v9.0.0");
        fs::create_dir_all(repo.join("target/release/streamline")).unwrap();
        fs::create_dir_all(repo.join("target/shader-replace/x")).unwrap();
        fs::write(repo.join(".larp-root"), "").unwrap();
        fs::write(repo.join("target/release/vodka.exe"), "").unwrap();
        fs::write(repo.join("target/release/SDL3.dll"), "").unwrap();
        fs::write(repo.join("target/release/streamline/sl.interposer.dll"), "").unwrap();
        fs::create_dir_all(t.path().join("shared-cache")).unwrap();
        fs::write(
            repo.join("vodka-env.cmd"),
            format!(
                "@echo off\r\nset \"LARP_CACHE_DIR={}\"\r\nset \"LARP_SHADER_REPLACE=%~dp0target\\shader-replace\"\r\nset \"LARP_RT=hardware\"\r\nset \"VODKA_CONSOLE_ARG=--console series-s\"\r\nset \"LARP_GAME_EXE=%GAMEDIR%\\x.exe\"\r\n",
                t.path().join("shared-cache").display()
            ),
        )
        .unwrap();
        // The same repo's portable export, still inside it.
        let port = repo.join("portable");
        fs::create_dir_all(port.join("dlss")).unwrap();
        fs::create_dir_all(port.join("cache")).unwrap();
        fs::write(port.join("vodka.exe"), "").unwrap();
        fs::write(port.join("dlss/nvngx_dlss.dll"), "").unwrap();

        let mut d = detect(&Kinds::built_in(), &repo);
        d.sort_by(|a, b| a.install.exe.cmp(&b.install.exe));
        assert_eq!(d.len(), 2);
        let (p, b) = (&d[0], &d[1]);
        assert_eq!(b.layout, "build");
        assert_eq!(b.install.name, "VODKA v9.0.0");
        assert!(
            b.install.shader_replace.ends_with(r"target\shader-replace"),
            "{}",
            b.install.shader_replace
        );
        assert!(b.install.cache_dir.ends_with("shared-cache"));
        assert!(b.install.streamline_dir.ends_with("streamline"));
        assert!(b.install.sdl_path.ends_with("release"));
        assert_eq!(b.install.console, "series-s");
        assert_eq!(b.install.extra_env, vec!["LARP_RT=hardware".to_string()]);

        assert_eq!(p.layout, "portable");
        assert_eq!(p.install.name, "VODKA v9.0.0 (portable)");
        assert!(p.install.dlss_path.ends_with("dlss"));
        // portable\cache is inside the repo's .larp-root tree: fine for a portable layer, noted.
        assert!(
            p.install.cache_dir.ends_with("portable\\cache"),
            "{}",
            p.install.cache_dir
        );
        assert!(p.check.iter().any(|c| c.contains(".larp-root")));
        assert!(!p.check.is_empty());
    }

    /// Lays out empty files (`x/`: a folder) under `top`.
    fn tree(top: &Path, files: &str) {
        for f in files.split_whitespace() {
            let p = top.join(f);
            if f.ends_with('/') {
                fs::create_dir_all(p).unwrap();
            } else {
                fs::create_dir_all(p.parent().unwrap()).unwrap();
                fs::write(p, "x").unwrap();
            }
        }
    }

    /// Unpacked releases and fresh source builds, as each project makes them: nothing of the
    /// person's own in them (no `*-env.cmd`, SOURCE-COMMIT.txt or named version folder).
    #[test]
    fn releases_and_clean_source_builds() {
        let t = tempfile::tempdir().unwrap();
        // (folder, its files, type, layout, name, shader folder, streamline folder)
        let cases = [
            ("vodka-win64", "vodka.exe vodka-launcher.exe shader-replace/a.bin scripts/get-runtimes.ps1 linux/run.sh",
                "vodka", "release", "VODKA-win64", "shader-replace", ""),
            ("vodka", "Cargo.toml target/x86_64-pc-windows-msvc/release/vodka.exe target/shader-replace/a.bin",
                "vodka", "build", "VODKA", "target\\shader-replace", ""),
            ("tequila-win64", "tequila.exe tequila-launcher.exe shader-replace/a.bin shader-replace/nvidia-od/a.bin scripts/get-runtimes.ps1",
                "tequila", "release", "Tequila-win64", "shader-replace", ""),
            ("tequila", "Cargo.toml .larp-root scripts/get-runtimes.ps1 target/release/tequila.exe target/shader-replace/a.bin",
                "tequila", "build", "Tequila", "target\\shader-replace", ""),
            ("Larp", "configure.cmd series-x.cmd options.ini bin/larp.exe bin/dlss/nvngx_dlss.dll bin/streamline/sl.interposer.dll bin/shader-replace/a.bin",
                "larp", "release", "Larp", "bin\\shader-replace", "bin\\streamline"),
            ("larp-main", "Cargo.toml target/release/larp.exe target/shader-replace/a.bin",
                "larp", "build", "larp-main", "target\\shader-replace", ""),
            ("LarpMoreBetter-0.8.1", "larp-launcher.exe recomplauncher.json bin/larp.exe bin/larp-znver5.exe bin/SDL3.dll bin/dlss/nvngx_dlssd.dll bin/streamline/sl.interposer.dll bin/shader-replace/MANIFEST.json cache-v06/",
                "larp-more-better", "release", "LarpMoreBetter-0.8.1", "bin\\shader-replace", "bin\\streamline"),
            ("renamed", "Cargo.toml packaging/frontier-launcher/ps5-pro.cmd launcher/recomplauncher.json target/release/larp.exe",
                "larp-more-better", "build", "renamed", "", ""),
            ("Darner-win", "Play-Darner.cmd darner-3d-rtx-pareto-residency.exe",
                "darner", "release", "Darner-win", "", ""),
            ("Darner-src", "Play-Darner.cmd target/fast/darner.exe",
                "darner", "build", "Darner-src", "", ""),
            ("mandy-main", "d3d12/Cargo.toml d3d12/target/diag/leonida.exe",
                "mandy", "build", "mandy-main", "", ""),
            ("Suspect-1.2.0", "victory-suspect.exe build-info.json SOURCE.txt default-settings.ini SDL3.dll D3D12/D3D12Core.dll fsr/a.dll shader-replace/a.bin mods/BogdyMenu.zip",
                "victory-suspect", "release", "Suspect-1.2.0", "shader-replace", ""),
            // Where its own launcher unpacks a release.
            ("VIctorySuspect", "suspect-cache/ versions/v1.2.0/victory-suspect.exe versions/v1.2.0/streamline/sl.interposer.dll versions/v1.2.0/shader-replace/a.bin",
                "victory-suspect", "release", "VIctorySuspect", "versions\\v1.2.0\\shader-replace", "versions\\v1.2.0\\streamline"),
            // Its build script's output; cargo's copy of the same exe isn't a second layer.
            ("Suspect-src", "engine/Cargo.toml build/engine/1.2.0-87c2568b-20261220-101500/victory-suspect.exe build/engine/1.2.0-87c2568b-20261220-101500/shader-replace/a.bin target/engine-release/suspect/bogdy.exe",
                "victory-suspect", "release", "Suspect-src", "build\\engine\\1.2.0-87c2568b-20261220-101500\\shader-replace", ""),
            ("Suspect-cargo", "engine/Cargo.toml engine/target/suspect/bogdy.exe engine/target/shader-replace/a.bin engine/target/suspect/build/x/bogdy.exe",
                "victory-suspect", "build", "Suspect-cargo", "engine\\target\\shader-replace", ""),
            ("victory-win", "Play-VIctory.cmd victory-3d-rtx-pareto-residency.exe",
                "victory", "release", "Victory-win", "", ""),
            ("Vice-Tay", "Cargo.toml .victory-root target/diag/victory.exe target/diag/D3D12/D3D12Core.dll",
                "victory", "build", "Vice-Tay", "", ""),
            ("VIctory-Neo", "Cargo.toml target/release/victory.exe target/release/build/x/victory.exe nvidia-sdk/Streamline/bin/x64/sl.interposer.dll",
                "victory", "build", "VIctory-Neo", "", "nvidia-sdk\\Streamline\\bin\\x64"),
        ];
        let game = t.path().join("game");
        tree(&game, "game_scarlett_master.exe");
        for (folder, files, kind, layout, name, shaders, streamline) in cases {
            let top = t.path().join(folder);
            tree(&top, files);
            fs::write(top.join("game-dir.txt"), format!("\"{}\"\r\n", game.display())).unwrap();
            let all = detect(&Kinds::built_in(), &top);
            assert_eq!(all.len(), 1, "{folder}");
            let (d, i) = (&all[0], &all[0].install);
            assert_eq!((i.kind.as_str(), d.layout.as_str(), i.name.as_str()), (kind, layout, name), "{folder}");
            let at = |p: &str| if p.is_empty() { String::new() } else { norm(&top.join(p)) };
            assert_eq!((&i.shader_replace, &i.streamline_dir), (&at(shaders), &at(streamline)), "{folder}");
            assert_eq!(d.game_dir.as_deref(), Some(norm(&game).as_str()), "{folder}");
            assert_eq!(d.maybe, Vec::<String>::new(), "{folder}");
        }
        let lmb = &detect(&Kinds::built_in(), &t.path().join("LarpMoreBetter-0.8.1"))[0].install;
        assert!(lmb.cache_dir.ends_with("cache-v06") && lmb.sdl_path.ends_with("bin"), "{lmb:?}");
        let suspect = &detect(&Kinds::built_in(), &t.path().join("VIctorySuspect"))[0].install;
        assert!(suspect.cache_dir.ends_with("suspect-cache"), "{suspect:?}");
    }

    /// The values a Victory build comes with are used, as a line of the layer's own that wins over
    /// the type's; one exe put in the game's folder finds the game.
    #[test]
    fn victorys_own_script_and_its_exe_in_the_game_folder() {
        let t = tempfile::tempdir().unwrap();
        tree(t.path(), "v/victory-3d-rtx-pareto-residency.exe dump/victory.exe dump/game_scarlett_master.exe");
        fs::write(t.path().join("v/Play-VIctory.cmd"), concat!(
            "if not defined VICTORY_GAME_DIR set \"VICTORY_GAME_DIR=%~dp0..\\dump\"\r\n",
            "if not defined VICTORY_AMBIENT_AIR set \"VICTORY_AMBIENT_AIR=1.5\"\r\n",
        )).unwrap();
        let game = norm(&t.path().join("dump"));
        let v = detect(&Kinds::built_in(), &t.path().join("v")).remove(0);
        assert_eq!(v.install.extra_env, ["VICTORY_AMBIENT_AIR=1.5"]);
        assert_eq!(v.game_dir.as_deref(), Some(game.as_str()));
        let one = detect(&Kinds::built_in(), &t.path().join("dump")).remove(0);
        assert_eq!((one.install.kind.as_str(), one.game_dir.as_deref()), ("victory", Some(game.as_str())));
    }

    #[test]
    fn the_layers_cmd_files_offer_their_variables() {
        let t = tempfile::tempdir().unwrap();
        let (top, game) = (t.path().join("Darner-win"), t.path().join("dump"));
        tree(t.path(), "Darner-win/darner.exe dump/game_scarlett_master.exe");
        fs::write(top.join("Play-Darner.cmd"), concat!(
            "if not defined DARNER_GAME_DIR set \"DARNER_GAME_DIR=%~dp0..\\dump\"\r\n",
            "if not defined DARNER_THIN set \"DARNER_THIN=1\"\r\nset \"DARNER_RELAY=2\"\r\n",
            "set \"runner=%~dp0darner.exe\"\r\nif exist x set \"DARNER_LOG=warn\"\r\n",
        )).unwrap();
        let play = detect(&Kinds::built_in(), &top).remove(0);
        let said = |d: &Detected| d.vars.iter().map(|v| format!("{} {}={} {}", v.file, v.name, v.value, v.on)).collect::<Vec<_>>();
        assert_eq!(said(&play), ["Play-Darner.cmd DARNER_RELAY=2 false", "Play-Darner.cmd DARNER_THIN=1 false"]);
        assert_eq!(play.install.extra_env, Vec::<String>::new(), "only offered");
        assert_eq!((play.unread.len(), play.unread[0].line), (1, 5));
        assert_eq!(play.game_dir.as_deref(), Some(norm(&game).as_str()));
        // Its settings script is used, and the same value from another file isn't offered again.
        fs::write(top.join("darner-env.cmd"), "set \"DARNER_THIN=1\"\r\nset \"DARNER_RELAY=0\"\r\n").unwrap();
        let both = detect(&Kinds::built_in(), &top).remove(0);
        assert_eq!(said(&both), ["darner-env.cmd DARNER_RELAY=0 true", "darner-env.cmd DARNER_THIN=1 true", "Play-Darner.cmd DARNER_RELAY=2 false"]);
        assert_eq!(both.install.extra_env, ["DARNER_RELAY=0", "DARNER_THIN=1"]);
    }

    /// Suspect's own script before its first start: a cache still to be made, and no FSR yet.
    #[test]
    fn a_script_may_name_folders_that_arent_there_yet() {
        let t = tempfile::tempdir().unwrap();
        tree(t.path(), "suspect/victory-suspect.exe");
        let script = |to: &str| fs::write(t.path().join("suspect/suspect-env.cmd"), format!(
            "set \"SUSPECT_CACHE_DIR={to}\"\r\nset \"SUSPECT_FSR_PATH=%~dp0fsr\"\r\nset \"SUSPECT_RT=hardware\"\r\n"
        )).unwrap();
        let cache = t.path().join("shared-cache");
        script(&cache.display().to_string());
        let v = detect(&Kinds::built_in(), &t.path().join("suspect")).remove(0);
        assert_eq!(v.install.extra_env, ["SUSPECT_RT=hardware"]);
        assert_eq!(v.install.cache_dir, norm(&cache));
        assert!(v.check.iter().any(|c| c.contains("shared-cache")));
        // Nothing that could hold it: the usual folder.
        script(&t.path().join("gone").join("cache").display().to_string());
        fs::create_dir(t.path().join("suspect/fsr")).unwrap();
        let v = detect(&Kinds::built_in(), &t.path().join("suspect")).remove(0);
        assert!(v.install.cache_dir.ends_with("suspect-cache"));
        assert_eq!(v.install.extra_env.len(), 2);
    }

    #[test]
    fn a_preload_scripts_switch_is_not_offered() {
        let t = tempfile::tempdir().unwrap();
        tree(t.path(), "larp-1/larp.exe");
        fs::write(t.path().join("larp-1/preload.cmd"), "set \"LARP_PRELOAD=1\"\r\nset \"LARP_CORES=tiers\"\r\n").unwrap();
        let v = detect(&Kinds::built_in(), t.path()).remove(0).vars;
        assert_eq!(v.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["LARP_CORES"]);
    }

    /// A changed layout is a new type file, not a new launcher.
    #[test]
    fn a_type_file_says_where_the_exe_and_its_files_are() {
        let t = tempfile::tempdir().unwrap();
        let top = t.path().join("Next");
        tree(&top, "app/win64/larp.exe libs/sl/sl.interposer.dll shaders/a.bin");
        let kinds = crate::layertypes::build(&[("larp.json".into(), r#"{ "format": 1, "id": "larp",
            "detect": { "exeFolders": ["app/*"] },
            "paths": { "shaderReplace": { "look": ["{layerDir}/shaders"] } },
            "libraries": { "streamline": { "look": ["{layerDir}/libs/sl"] } } }"#.into())]);
        assert_eq!(kinds.problems, []);
        let i = &detect(&kinds, &top)[0].install;
        assert_eq!((i.name.as_str(), i.kind.as_str()), ("Next", "larp"));
        assert!(i.shader_replace.ends_with("Next\\shaders") && i.streamline_dir.ends_with("libs\\sl"), "{i:?}");
    }

    /// The real folders under VD_REAL_DIR (skipped when it isn't set).
    #[test]
    fn real_folders() {
        let Some(base) = std::env::var_os("VD_REAL_DIR") else {
            return;
        };
        let base = Path::new(&base);
        if !base.exists() {
            return;
        }
        for f in [
            "vodka-v0.7.0",
            "vodka-v0.6.0",
            "larp-v1.3.0",
            "larp-v1.2.6-rc2",
        ] {
            for d in detect(&Kinds::built_in(), &base.join(f)) {
                eprintln!(
                    "{f} [{}] {:#?}\n  found {:?}\n  check {:?}\n  game {:?}",
                    d.layout, d.install, d.found, d.check, d.game_dir
                );
                assert!(!d.install.cache_dir.is_empty());
            }
        }
    }

    #[test]
    fn minixs_darner_and_mandy_are_found_with_their_own_variables() {
        let t = tempfile::tempdir().unwrap();
        let top = t.path();
        let x = top.join("MiniXS-2.2");
        let d = top.join("Darner").join("bin");
        let m = top.join("mandy").join("d3d12").join("target").join("diag");
        for p in [&x, &d, &m] {
            fs::create_dir_all(p).unwrap();
        }
        fs::write(x.join("MiniXS.exe"), "").unwrap();
        fs::write(d.join("darner.exe"), "").unwrap();
        fs::create_dir_all(d.join("dlss")).unwrap();
        fs::write(d.join("dlss").join("nvngx_dlss.dll"), "").unwrap();
        fs::write(
            d.join("darner-env.cmd"),
            "set \"DARNER_THIN=1\"\r\nset \"DARNER_DATA_DIR=C:\\x\"\r\nset \"LARP_RT=off\"\r\n",
        )
        .unwrap();
        fs::write(m.join("leonida.exe"), "").unwrap();
        fs::write(top.join("mandy").join("d3d12").join("Cargo.toml"), "").unwrap();
        let mut found = detect(&Kinds::built_in(), top);
        found.sort_by(|a, b| a.install.kind.cmp(&b.install.kind));
        let kinds: Vec<&str> = found.iter().map(|f| f.install.kind.as_str()).collect();
        assert_eq!(kinds, ["darner", "mandy", "minixs"]);
        let darner = &found[0].install;
        assert!(darner.dlss_path.ends_with("dlss"));
        assert!(darner.extra_env.contains(&"DARNER_THIN=1".to_string()));
        assert!(
            !darner
                .extra_env
                .iter()
                .any(|e| e.starts_with("DARNER_DATA_DIR")),
            "Vice Deck sets the data folder itself"
        );
        assert_eq!(found[1].layout, "build");
        assert_eq!(
            found[1].install.name, "mandy",
            "the checkout, not its d3d12 folder"
        );
        assert!(found[1].install.cache_dir.ends_with("mandy-cache"));
        let dirs = candidate_dirs(&Kinds::built_in(), &top.join("launcher"), false);
        assert!(dirs.contains(&top.join("MiniXS-2.2")) && dirs.contains(&top.join("mandy")));
    }

    /// Every layer under VD_REAL_DIR as it is recognised, written to VD_DUMP to compare two builds.
    /// VD_TYPE_FILES: a folder of added type files to use as well. Only reads the layers.
    #[test]
    fn real_folders_to_a_file() {
        let var = |n: &str| std::env::var_os(n).map(PathBuf::from);
        let (Some(base), Some(out)) = (var("VD_REAL_DIR"), var("VD_DUMP")) else { return };
        let added: Vec<(String, String)> = var("VD_TYPE_FILES")
            .and_then(|d| fs::read_dir(d).ok())
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| (e.file_name().to_string_lossy().into_owned(), fs::read_to_string(e.path()).unwrap()))
            .collect();
        let kinds = crate::layertypes::build(&added);
        assert_eq!(kinds.problems, []);
        let mut dirs: Vec<PathBuf> = fs::read_dir(base).unwrap().flatten().map(|e| e.path()).collect();
        dirs.retain(|p| p.is_dir() && !p.ends_with("project_launcher"));
        dirs.sort();
        let mut s = String::new();
        for d in dirs {
            let mut v = detect(&kinds, &d);
            v.sort_by(|a, b| a.install.exe.cmp(&b.install.exe));
            for x in v {
                s += &format!(
                    "{} [{}] kind={} name={}\n  {}\n  found {:?}\n  check {:?}\n",
                    x.install.exe, x.layout, x.install.kind, x.install.name,
                    serde_json::to_string(&x.install).unwrap(), x.found, x.check
                );
                if std::env::var_os("VD_CMD").is_some() {
                    for v in &x.vars {
                        s += &format!("  {} {}: {}={}\n", if v.on { "on " } else { "off" }, v.file, v.name, v.value);
                    }
                    for u in &x.unread {
                        s += &format!("  ??? {}:{}: {}\n", u.file, u.line, u.text);
                    }
                }
            }
        }
        fs::write(out, s).unwrap();
    }
}
