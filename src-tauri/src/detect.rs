//! Find layer installs inside a folder and fill in every path that can be found.
//!
//! Layouts handled:
//! - source build: `<repo>\target\release\{larp,vodka}.exe`, shaders in `<repo>\target\shader-replace`,
//!   settings in `<repo>\{larp,vodka}-env.cmd`;
//! - portable export (`export-portable.cmd`): `<dir>\{larp,vodka}.exe` beside `shader-replace\`,
//!   `streamline\`, `dlss\`, `cache\`, `SDL3.dll` and `{larp,vodka}-env.cmd`, either still inside
//!   the repo (`<repo>\portable`) or copied anywhere;
//! - release download: the exe at the top of the folder with its files beside it.
//!
//! The env script is read first (its `set "NAME=value"` lines, with `%~dp0` and earlier variables
//! expanded); what it doesn't name is looked for on disk.
use crate::store::Install;
use crate::util::under_larp_root;
use serde::Serialize;
use std::collections::BTreeMap;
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
    /// Already in the launcher's list of installs.
    pub known: bool,
}

/// Kind, its exe (lowercase) and the prefix of its environment variables.
const KINDS: [(&str, &str, &str); 5] = [
    ("vodka", "vodka.exe", "LARP"),
    ("larp", "larp.exe", "LARP"),
    ("minixs", "minixs.exe", "LARP"),
    ("darner", "darner.exe", "DARNER"),
    ("mandy", "leonida.exe", "LEONIDA"),
];

/// The prefix of a kind's environment variables (`LARP` unless the kind has its own).
fn prefix_of(kind: &str) -> &'static str {
    KINDS
        .iter()
        .find(|(k, _, _)| *k == kind)
        .map_or("LARP", |(_, _, p)| p)
}

/// Folder names "Find installs next to the launcher" walks into.
const FOLDER_STARTS: [&str; 6] = ["larp", "vodka", "minixs", "darner", "mandy", "leonida"];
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

fn find_exes(dir: &Path, depth: usize, out: &mut Vec<(String, PathBuf)>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut subdirs = vec![];
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_lowercase();
        if p.is_dir() {
            // `d3d12\` is the Agility SDK's folder beside an exe, except in a mandy checkout,
            // where it is the runtime's own source tree (`d3d12\Cargo.toml`).
            let walk = !SKIP.contains(&name.as_str())
                || (name == "d3d12" && p.join("Cargo.toml").is_file());
            if depth > 0 && walk && !name.ends_with("-cache") {
                subdirs.push(p);
            }
        } else if let Some((kind, _, _)) = KINDS.iter().find(|(_, exe, _)| *exe == name) {
            out.push((kind.to_string(), p));
        }
    }
    subdirs.sort();
    for d in subdirs {
        find_exes(&d, depth - 1, out);
    }
}

/// `set "NAME=value"` lines of a .cmd file, in order, with `%~dp0` and `%NAME%` expanded.
/// Lines inside `if` blocks and values that still hold a `%` are left out.
pub fn read_env_cmd(path: &Path) -> BTreeMap<String, String> {
    let mut vars: BTreeMap<String, String> = BTreeMap::new();
    let Ok(text) = crate::util::read_text(path) else {
        return vars;
    };
    let dp0 = format!("{}\\", path.parent().unwrap_or(Path::new(".")).display());
    for line in text.lines() {
        let l = line.trim();
        let Some(rest) = l
            .strip_prefix("set \"")
            .or_else(|| l.strip_prefix("SET \""))
        else {
            continue;
        };
        let Some(body) = rest.strip_suffix('"') else {
            continue;
        };
        let Some((k, v)) = body.split_once('=') else {
            continue;
        };
        let mut v = v.replace("%~dp0", &dp0);
        for (name, val) in &vars {
            v = v.replace(&format!("%{name}%"), val);
        }
        if v.contains('%') {
            continue;
        }
        vars.insert(k.trim().to_string(), v);
    }
    vars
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

pub fn detect_exe(kind: &str, exe: &Path) -> Detected {
    let exe_dir = exe.parent().unwrap_or(Path::new(".")).to_path_buf();
    let in_target = exe_dir.parent().is_some_and(|p| {
        p.file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("target"))
    });
    let repo = if in_target {
        exe_dir.parent().unwrap().parent().unwrap().to_path_buf()
    } else if exe_dir
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("portable"))
        && exe_dir
            .parent()
            .is_some_and(|p| p.join(".larp-root").exists())
    {
        exe_dir.parent().unwrap().to_path_buf()
    } else {
        exe_dir.clone()
    };
    // An older mandy checkout builds its runtime in `<mandy>\d3d12\target`: the checkout is mandy.
    let repo = match repo.parent() {
        Some(up)
            if in_target
                && repo
                    .file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case("d3d12")) =>
        {
            up.to_path_buf()
        }
        _ => repo,
    };
    // larp-more-better runs a larp.exe of its own: told apart by its SOURCE-COMMIT.txt or name.
    let kind: &str = if kind == "larp" && is_larp_more_better(&repo, &exe_dir) {
        "larp-more-better"
    } else {
        kind
    };
    let layout = if in_target {
        "build"
    } else if has(&exe_dir, &format!("{kind}-env.cmd")) || exe_dir.join("cache").is_dir() {
        "portable"
    } else {
        "release"
    };
    let mut found = vec![];
    let mut check = vec![];
    let pre = prefix_of(kind);
    let v = |name: &str| format!("{pre}_{name}");

    // The env script beside the exe (portable) or at the repo's top (build).
    // The repo's script describes its build; a portable folder has its own.
    let mut scripts = vec![exe_dir.join(format!("{kind}-env.cmd"))];
    if in_target {
        scripts.push(repo.join(format!("{kind}-env.cmd")));
    }
    let script = scripts.into_iter().find(|p| p.is_file());
    let env = script.as_deref().map(read_env_cmd).unwrap_or_default();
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

    let shader_replace = from_env(
        &v("SHADER_REPLACE"),
        &mut found,
        tr!("detect.shader_replace"),
    )
    .or_else(|| {
        let r = first_dir(
            vec![
                repo.join("target").join("shader-replace"),
                exe_dir.join("shader-replace"),
            ],
            &|p| {
                fs::read_dir(p)
                    .map(|mut r| r.next().is_some())
                    .unwrap_or(false)
            },
        );
        if r.is_some() {
            found.push(tr!("detect.shader_replace_found_on_disk").to_string());
        }
        r
    });
    let streamline =
        from_env(&v("STREAMLINE_DIR"), &mut found, tr!("detect.streamline")).or_else(|| {
            let r = first_dir(vec![exe_dir.join("streamline")], &|p| {
                has(p, "sl.interposer.dll")
            });
            if r.is_some() {
                found.push(tr!("detect.streamline_streamline_beside_the_exe").to_string());
            }
            r
        });
    let dlss = from_env(&v("DLSS_PATH"), &mut found, "DLSS").or_else(|| {
        let mut cands = vec![exe_dir.join("dlss")];
        // A DLSS SDK unpacked next to the layers (dlss-310.9.16\bin\x64).
        if let Some(parent) = repo.parent() {
            if let Ok(rd) = fs::read_dir(parent) {
                let mut sdks: Vec<PathBuf> = rd
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        p.is_dir()
                            && p.file_name().is_some_and(|n| {
                                n.to_string_lossy().to_lowercase().starts_with("dlss")
                            })
                    })
                    .collect();
                sdks.sort();
                sdks.reverse();
                for s in sdks {
                    cands.push(s.join("bin").join("x64"));
                    cands.push(s);
                }
            }
        }
        let r = first_dir(cands, &|p| has(p, "nvngx_dlss.dll"));
        if let Some(d) = &r {
            found.push(tr!("detect.dlss_found_on_disk", d = d));
        }
        r
    });
    let sdl = from_env(&v("SDL_PATH"), &mut found, "SDL").or_else(|| {
        if has(&exe_dir, "SDL3.dll") {
            found.push(tr!("detect.sdl_sdl3_dll_beside_the_exe").to_string());
            Some(norm(&exe_dir))
        } else {
            None
        }
    });
    // The cache: the script's, else cache\ beside the exe, else <repo>-cache next to the repo.
    // Inside a .larp-root tree is refused only by a source build; elsewhere it's just noted.
    let source = crate::run::is_source_build(exe);
    let env_cache = from_env(&v("CACHE_DIR"), &mut found, tr!("detect.cache"));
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
        let own = exe_dir.join("cache");
        if own.is_dir() && (!source || under_larp_root(&own).is_none()) {
            found.push(tr!("detect.cache_cache_beside_the_exe").to_string());
            if under_larp_root(&own).is_some() {
                check.push(tr!("detect.cache_cache_beside_the_exe_is").to_string());
            }
            return Some(norm(&own));
        }
        let sib = repo.with_file_name(format!(
            "{}-cache",
            repo.file_name().unwrap().to_string_lossy()
        ));
        if sib.is_dir() {
            found.push(tr!("detect.cache_the_folder_named_install_cache").to_string());
        } else {
            check.push(tr!(
                "detect.cache_none_found_is_suggested_the",
                a0 = sib.display()
            ));
        }
        Some(norm(&sib))
    });
    let console = ["VODKA_CONSOLE_ARG".to_string(), v("CONSOLE_ARG")]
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
    let extra_env: Vec<String> = env
        .iter()
        .filter(|(k, _)| {
            let u = k.to_ascii_uppercase();
            let ours = ["LARP_", "VODKA_", &format!("{pre}_")]
                .iter()
                .find_map(|p| u.strip_prefix(*p).map(str::to_string));
            ours.is_some_and(|rest| !MANAGED.contains(&rest.as_str()))
        })
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    if !extra_env.is_empty() {
        found.push(tr!(
            "detect.extra_environment_setting_from",
            len = extra_env.len(),
            script_name = script_name
        ));
    }
    if kind == "vodka" && in_target && shader_replace.is_none() {
        check.push(tr!("detect.shader_replace_not_found_build_the").to_string());
    }
    if streamline.is_none() {
        check.push(tr!("detect.streamline_not_found_only_needed_for").to_string());
    }
    let game_dir = env
        .get(&v("GAME_DIR"))
        .filter(|g| Path::new(g).join("game_scarlett_master.exe").is_file())
        .cloned()
        .or_else(|| {
            // Portable exports remember it in game-dir.txt.
            crate::util::read_text(&exe_dir.join("game-dir.txt"))
                .ok()
                .map(|t| t.trim().trim_matches('"').to_string())
                .filter(|g| Path::new(g).join("game_scarlett_master.exe").is_file())
        });

    let base = repo.file_name().unwrap().to_string_lossy().into_owned();
    let mut name = base.replace("-v", " v").replace("vodka", "VODKA");
    if layout == "portable" && exe_dir != repo {
        name.push_str(" (portable)");
    }
    Detected {
        install: Install {
            name,
            kind: kind.into(),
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
        known: false,
    }
}

/// A larp.exe that belongs to larp-more-better (its own kind: other variables and settings).
fn is_larp_more_better(repo: &Path, exe_dir: &Path) -> bool {
    [repo, exe_dir].iter().any(|d| {
        d.file_name()
            .is_some_and(|n| n.to_string_lossy().to_lowercase().contains("larp-more-better"))
            || crate::util::read_text(&d.join("SOURCE-COMMIT.txt"))
                .is_ok_and(|t| t.trim_start().to_lowercase().starts_with("larp-more-better"))
            || d.join("ps5-pro.cmd").is_file()
    })
}

/// Every install inside `folder` (searching four levels down).
pub fn detect(folder: &Path) -> Vec<Detected> {
    let mut exes = vec![];
    // The folder itself may be target\release or the exe's folder.
    find_exes(folder, 4, &mut exes);
    exes.into_iter()
        .map(|(kind, exe)| detect_exe(&kind, &exe))
        .collect()
}

/// The folders "Find installs next to the launcher" looks in: every `larp*` / `vodka*` /
/// `minixs*` / `darner*` / `mandy*` / `leonida*` folder
/// inside the launcher's own folder and beside it, and with `wider` also one level further up.
pub fn candidate_dirs(exe_dir: &Path, wider: bool) -> Vec<PathBuf> {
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
            if FOLDER_STARTS.iter().any(|s| n.starts_with(s)) && !out.contains(&d) {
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
            names(candidate_dirs(&launcher, false)),
            ["vodka-inside", "larp-1.3"]
        );
        assert_eq!(
            names(candidate_dirs(&launcher, true)),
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

        let mut d = detect(&repo);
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
            for d in detect(&base.join(f)) {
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
        let mut found = detect(top);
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
        let dirs = candidate_dirs(&top.join("launcher"), false);
        assert!(dirs.contains(&top.join("MiniXS-2.2")) && dirs.contains(&top.join("mandy")));
    }
}
