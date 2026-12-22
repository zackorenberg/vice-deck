//! "Show command": what Play would start right now, as a command line and its variables, each
//! with where its value comes from. It starts nothing and writes nothing.
//!
//! The start itself is put together by `run::assemble`, the same as for a real one. Where a
//! value comes from is found by putting it together again and again, each time with one more
//! place taken into account, in the order Play goes by: a variable belongs to the last place
//! that changed it.
use crate::kinds::{Kind, Kinds, Ver};
use crate::model::{self, Player, PlayerPaths};
use crate::run::{self, Parts};
use crate::AppState;
use crate::store::{Config, Install, Root};
use anyhow::Result;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;

/// Where a variable's value comes from, in the order Play goes by (later wins).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum From {
    /// The layer's type, and the folders every start has (game, cache, player's data).
    Type,
    Libraries,
    EveryLayer,
    Layer,
    LayerOptions,
    Profile,
    Player,
    Dlss5,
}

#[derive(Debug, Serialize)]
pub struct Var {
    pub name: String,
    pub value: String,
    pub from: From,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub layer: String,
    pub player: String,
    pub profile: String,
    /// The folder it starts in.
    pub dir: String,
    pub command: String,
    pub vars: Vec<Var>,
    /// Windows' own variables go along too, except those that start with one of these.
    pub without: Vec<String>,
    /// Why Play would refuse to start it as things are.
    pub problems: Vec<String>,
}

struct Inputs<'a> {
    root: &'a Root,
    cfg: &'a Config,
    kinds: &'a Kinds,
    /// The layer as saved, before the settings profile's options are put in.
    saved: &'a Install,
    /// What `parts_for` returned.
    inst: &'a Install,
    kind: &'a Kind,
    player: &'a Player,
    data_dir: PathBuf,
    player_mods: PathBuf,
    version: Option<Ver>,
}

fn preview(p: &Inputs) -> Result<Preview> {
    let console = crate::console_value(p.player, p.inst);
    let (mode, args, extra_env) = run::tool_start(p.kind, p.cfg, p.root, &console, "play", false)?;
    let exe = p.root.resolve(&p.inst.exe);
    let mut problems = run::validate_install(p.root, p.kinds, p.inst);
    let game = p.root.resolve(&p.cfg.game_dir).join(&p.cfg.game_exe_name);
    if !game.is_file() {
        problems.push(tr!("run.game_executable_not_found", a0 = game.display()));
    }
    let dlss5 = run::dlss5_env(p.root, &exe, p.kind, p.inst, p.player, &p.player_mods).unwrap_or_else(|x| {
        problems.push(format!("{x:#}"));
        vec![]
    });

    // Nothing but the type and the folders to begin with; each step adds one place.
    let mut cfg = Config { global_env: vec![], ..p.cfg.clone() };
    let mut inst = Install {
        dlss_path: String::new(),
        streamline_dir: String::new(),
        sdl_path: String::new(),
        file_dirs: Default::default(),
        shared: Default::default(),
        extra_env: vec![],
        found_env: Default::default(),
        options: Default::default(),
        ..p.inst.clone()
    };
    let mut player = Player { options: Default::default(), mods: String::new(), ..p.player.clone() };
    let mut dlss5_env: Vec<(String, String)> = vec![];
    let mut vars: Vec<Var> = vec![];
    let mut line = vec![];
    for from in [From::Type, From::Libraries, From::EveryLayer, From::Layer, From::LayerOptions, From::Profile, From::Player, From::Dlss5] {
        match from {
            From::Type => {}
            From::Libraries => {
                inst.dlss_path = p.inst.dlss_path.clone();
                inst.streamline_dir = p.inst.streamline_dir.clone();
                inst.sdl_path = p.inst.sdl_path.clone();
                inst.file_dirs = p.inst.file_dirs.clone();
                inst.shared = p.inst.shared.clone();
            }
            From::EveryLayer => cfg.global_env = p.cfg.global_env.clone(),
            From::Layer => {
                inst.extra_env = p.inst.extra_env.clone();
                inst.found_env = p.inst.found_env.clone();
            }
            From::LayerOptions => {
                inst.options = p.saved.options.clone();
                for k in ["dlss5", run::RESHADE_KEY, model::CONSOLE_KEY] {
                    inst.options.remove(k);
                }
            }
            From::Profile => inst.options = p.inst.options.clone(),
            From::Player => {
                player.options = p.player.options.clone();
                player.mods = p.player.mods.clone();
            }
            From::Dlss5 => dlss5_env = dlss5.clone(),
        }
        let (a, env) = run::assemble(
            std::iter::empty(),
            &Parts {
                cfg: &cfg,
                root: p.root,
                kinds: p.kinds,
                inst: &inst,
                kind: p.kind,
                player: &player,
                mode,
                data_dir: &p.data_dir,
                player_mods: &p.player_mods,
                version: p.version,
                dlss5_env: &dlss5_env,
                args: &args,
                extra_env: &extra_env,
            },
        );
        line = a;
        vars = env
            .into_iter()
            .map(|(name, value)| {
                let same = vars.iter().find(|v| v.name.eq_ignore_ascii_case(&name) && v.value == value);
                Var { from: same.map_or(from, |v| v.from), name, value }
            })
            .collect();
    }
    vars.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(Preview {
        layer: p.inst.name.clone(),
        player: p.player.name.clone(),
        profile: model::effective(p.root, p.cfg, p.player).0.map(|x| x.name).unwrap_or_default(),
        dir: exe.parent().map(|d| d.display().to_string()).unwrap_or_default(),
        command: run::command_line(&exe, &line),
        vars,
        without: run::own_prefixes(p.kind),
        problems,
    })
}

type S<'a> = tauri::State<'a, Arc<AppState>>;

/// For a player (the current one when none is named), on their layer or on `install_id`; or for
/// a settings profile on its own (`profile_id`), as a player with nothing but that profile.
#[tauri::command]
pub async fn start_preview(
    st: S<'_>,
    player_id: Option<String>,
    install_id: Option<String>,
    profile_id: Option<String>,
) -> std::result::Result<Preview, String> {
    let st = st.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (cfg, kinds) = (st.cfg.lock().unwrap().clone(), st.kinds.lock().unwrap().clone());
        let root = &st.root;
        let pid = player_id.filter(|s| !s.is_empty()).unwrap_or(cfg.current_player.clone());
        let player = match profile_id.filter(|s| !s.is_empty()) {
            Some(profile) => Player { profile, ..Default::default() },
            None if pid.is_empty() => Player::default(),
            None => model::load_player(&cfg.players_root(root), &pid)?,
        };
        let (player, inst, kind) = crate::parts_for(root, &cfg, &kinds, player, install_id)?;
        let pp = PlayerPaths::new(&cfg.players_root(root), if player.id.is_empty() { "-" } else { &player.id });
        // Known without asking the layer itself: this starts nothing.
        let version = crate::caps::version_of(&root.resolve(&inst.exe), &inst.name)
            .or_else(|| crate::caps::caps(root, &inst, Some(&kind)).ver());
        let saved = cfg.install(&inst.id).cloned().unwrap_or_default();
        preview(&Inputs {
            root,
            cfg: &cfg,
            kinds: &kinds,
            saved: &saved,
            inst: &inst,
            kind: &kind,
            player: &player,
            data_dir: pp.data(),
            player_mods: pp.mods(),
            version,
        })
    })
    .await
    .map_err(|x| x.to_string())?
    .map_err(|x: anyhow::Error| format!("{x:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::GlobalVar;
    use std::path::Path;

    fn from<'a>(p: &'a Preview, name: &str) -> Option<(&'a str, From)> {
        p.vars.iter().find(|v| v.name == name).map(|v| (v.value.as_str(), v.from))
    }

    fn options(o: &[(&str, &str)]) -> std::collections::BTreeMap<String, String> {
        o.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// VODKA with an option (its key, its variable, two choices), a game and nothing else.
    fn setup(t: &Path) -> (Root, Config, Kinds, Install, String, String, [String; 2]) {
        let root = Root { exe_dir: t.into(), root: t.into(), portable: true };
        std::fs::create_dir_all(t.join("layer")).unwrap();
        std::fs::write(t.join("layer").join("vodka.exe"), "x").unwrap();
        std::fs::write(t.join("game.exe"), "x").unwrap();
        let kinds = Kinds::built_in();
        let inst = Install {
            id: "one".into(),
            name: "One".into(),
            kind: "vodka".into(),
            exe: "layer\\vodka.exe".into(),
            cache_dir: "cache".into(),
            ..Default::default()
        };
        let cfg = Config {
            game_dir: ".".into(),
            game_exe_name: "game.exe".into(),
            installs: vec![inst.clone()],
            default_install: "one".into(),
            ..Default::default()
        };
        let (key, env, c) = kinds.kinds["vodka"]
            .launch_options
            .iter()
            .filter(|o| o.key != "dlss5" && o.since.is_empty())
            .find_map(|o| {
                let v: Vec<String> = o.choices.iter().map(|c| c.value.clone()).filter(|v| !v.is_empty()).collect();
                Some((o.key.clone(), o.env.clone()?, [v.first()?.clone(), v.get(1)?.clone()]))
            })
            .unwrap();
        (root, cfg, kinds, inst, key, env, c)
    }

    fn show(root: &Root, cfg: &Config, kinds: &Kinds, player: Player) -> Preview {
        let (player, inst, kind) = crate::parts_for(root, cfg, kinds, player, None).unwrap();
        let saved = cfg.install("one").unwrap().clone();
        preview(&Inputs {
            root,
            cfg,
            kinds,
            saved: &saved,
            inst: &inst,
            kind: &kind,
            player: &player,
            data_dir: root.root.join("p"),
            player_mods: root.root.join("m"),
            version: None,
        })
        .unwrap()
    }

    #[test]
    fn each_variable_says_which_place_set_it() {
        let t = tempfile::tempdir().unwrap();
        let (root, mut cfg, kinds, _, key, env, [a, b]) = setup(t.path());
        let plain = show(&root, &cfg, &kinds, Player::default());
        assert_eq!(from(&plain, "LARP_GAME_DIR").map(|x| x.1), Some(From::Type), "{:?}", plain.vars);
        assert!(plain.problems.is_empty(), "{:?}", plain.problems);
        assert!(plain.command.contains("vodka.exe"));
        assert!(plain.without.contains(&"VODKA_".to_string()));

        // A line for every layer, and the layer's own line for one of them, which wins.
        cfg.global_env = ["LARP_ONE=1", "LARP_TWO=1"].map(|l| GlobalVar { line: l.into(), on: true }).to_vec();
        cfg.installs[0].extra_env = vec!["LARP_TWO=2".into()];
        cfg.installs[0].options = options(&[(&key, &a)]);
        let p = show(&root, &cfg, &kinds, Player::default());
        assert_eq!(from(&p, "LARP_ONE"), Some(("1", From::EveryLayer)));
        assert_eq!(from(&p, "LARP_TWO"), Some(("2", From::Layer)));
        assert_eq!(from(&p, &env).map(|x| x.1), Some(From::LayerOptions));

        // The settings profile's option over the layer's, then the player's over both.
        let mut prof = model::Profile { name: "Fast".into(), options: options(&[(&key, &b)]), ..Default::default() };
        model::save_profile(&root, &mut prof).unwrap();
        let on = |o: &[(&str, &str)]| Player { profile: prof.id.clone(), options: options(o), ..Default::default() };
        let p = show(&root, &cfg, &kinds, on(&[]));
        assert_eq!(from(&p, &env).map(|x| x.1), Some(From::Profile));
        assert_eq!(p.profile, "Fast");
        let p = show(&root, &cfg, &kinds, on(&[(&key, &a)]));
        assert_eq!(from(&p, &env).map(|x| x.1), Some(From::Player));
    }

    #[test]
    fn it_is_the_start_play_makes_and_writes_nothing() {
        let t = tempfile::tempdir().unwrap();
        let (root, mut cfg, kinds, _, key, _, [a, _]) = setup(t.path());
        cfg.installs[0].options = options(&[(&key, &a)]);
        cfg.installs[0].args = vec!["--stream-budget 6000".into()];
        cfg.installs[0].shader_replace = "replace".into();
        let files = || {
            let mut v: Vec<_> = walkdir(t.path());
            v.sort();
            v
        };
        let before = files();
        let p = show(&root, &cfg, &kinds, Player { mods: "player".into(), ..Default::default() });
        assert_eq!(files(), before);
        // The same as the one the start is made with, all at once.
        let (player, inst, kind) = crate::parts_for(&root, &cfg, &kinds, Player { mods: "player".into(), ..Default::default() }, None).unwrap();
        let (mode, args, extra_env) = run::tool_start(&kind, &cfg, &root, "", "play", false).unwrap();
        let (args, mut env) = run::assemble(std::iter::empty(), &Parts {
            cfg: &cfg, root: &root, kinds: &kinds, inst: &inst, kind: &kind, player: &player, mode,
            data_dir: &t.path().join("p"), player_mods: &t.path().join("m"), version: None, dlss5_env: &[], args: &args, extra_env: &extra_env,
        });
        env.sort();
        assert_eq!(p.vars.iter().map(|v| (v.name.clone(), v.value.clone())).collect::<Vec<_>>(), env);
        assert_eq!(p.command, run::command_line(&root.resolve(&inst.exe), &args));
        assert!(p.command.contains("--stream-budget"));
    }

    #[test]
    fn what_play_would_refuse_is_said() {
        let t = tempfile::tempdir().unwrap();
        let (root, mut cfg, kinds, ..) = setup(t.path());
        cfg.game_exe_name = "gone.exe".into();
        let p = show(&root, &cfg, &kinds, Player { options: options(&[("reshade", "install")]), ..Default::default() });
        // No game, and DLSS 5 chosen without its files.
        assert_eq!(p.problems.len(), 2, "{:?}", p.problems);
        assert!(p.vars.iter().all(|v| v.from != From::Dlss5));
    }

    fn walkdir(d: &Path) -> Vec<PathBuf> {
        let mut out = vec![];
        for e in std::fs::read_dir(d).unwrap().flatten() {
            out.push(e.path());
            if e.path().is_dir() {
                out.extend(walkdir(&e.path()));
            }
        }
        out
    }
}
