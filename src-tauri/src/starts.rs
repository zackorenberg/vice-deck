//! A record of what every built-in layer type is started with: the arguments and variables of
//! each tool, each launch option's choices, mods, folders and extra lines, compared with
//! `testdata/starts.txt`. A change there is a change to how a layer starts: read the diff, then
//! run the tests with `UPDATE_STARTS=1` to accept it.
use crate::kinds::{Kind, Kinds, Ver, parse_ver};
use crate::model::Player;
use crate::run::{Mode, Parts, assemble, tool_start};
use crate::store::{Config, GlobalVar, Install, Root};
use std::collections::BTreeMap;
use std::path::Path;

struct Case<'a> {
    kinds: &'a Kinds,
    root: &'a Root,
    kind: &'a Kind,
    cfg: Config,
    inst: Install,
    player: Player,
    console: &'a str,
    tool: &'a str,
    takes_console: bool,
    version: Option<Ver>,
    dlss5_env: Vec<(String, String)>,
}

impl Case<'_> {
    fn line(&self, name: &str) -> String {
        let (mode, args, extra) = match tool_start(
            self.kind,
            &self.cfg,
            self.root,
            self.console,
            self.tool,
            self.takes_console,
        ) {
            Ok(x) => x,
            Err(e) => return format!("{name}: refused: {e}\n"),
        };
        let mode: Mode = mode;
        let (args, mut env) = assemble(
            std::iter::empty(),
            &Parts {
                cfg: &self.cfg,
                root: self.root,
                kinds: self.kinds,
                inst: &self.inst,
                kind: self.kind,
                player: &self.player,
                mode,
                data_dir: Path::new("P:\\data"),
                player_mods: Path::new("P:\\mods"),
                version: self.version,
                dlss5_env: &self.dlss5_env,
                args: &args,
                extra_env: &extra,
            },
        );
        env.sort();
        let base = self.root.root.display().to_string();
        let env: String = env
            .iter()
            .map(|(k, v)| format!("    {k}={v}\n"))
            .collect::<String>();
        format!("{name}: {}\n{env}", args.join(" ")).replace(&base, "{root}")
    }
}

fn starts() -> String {
    let t = tempfile::tempdir().unwrap();
    let root = Root {
        exe_dir: t.path().into(),
        root: t.path().into(),
        portable: true,
    };
    for (d, f) in [
        ("bare", "layer.exe"),
        ("full", "layer.exe"),
        ("full\\fsr", "amd_fidelityfx_loader_dx12.dll"),
        ("full\\xess", "libxess.dll"),
    ] {
        std::fs::create_dir_all(t.path().join(d)).unwrap();
        std::fs::write(t.path().join(d).join(f), "x").unwrap();
    }
    let kinds = Kinds::built_in();
    // Every option key of every type, with its first choice: what a profile made on one type
    // sends to another.
    let mut every: BTreeMap<String, String> = BTreeMap::new();
    for k in kinds.kinds.values() {
        for o in &k.launch_options {
            if let Some(c) = o.choices.first() {
                every.entry(o.key.clone()).or_insert(c.value.clone());
            }
        }
    }
    let mut out = String::new();
    for (id, kind) in &kinds.kinds {
        let base = || Case {
            kinds: &kinds,
            root: &root,
            kind,
            cfg: Config {
                game_dir: "G:\\Game".into(),
                game_exe_name: "game.exe".into(),
                ..Default::default()
            },
            inst: Install {
                id: "one".into(),
                kind: id.clone(),
                exe: "bare\\layer.exe".into(),
                cache_dir: "C:\\cache".into(),
                ..Default::default()
            },
            player: Player::default(),
            console: "",
            tool: "play",
            takes_console: false,
            version: None,
            dlss5_env: vec![],
        };
        let mut add = |name: &str, c: Case| out.push_str(&c.line(&format!("{id} / {name}")));

        let mut tools: Vec<String> = ["play", "reference", "config", "preload"]
            .map(String::from)
            .to_vec();
        if let Some(p) = &kind.preload {
            tools.extend(p.variants.keys().map(|v| format!("preload:{v}")));
        }
        tools.extend(kind.prepare_commands.keys().map(|c| format!("run:{c}")));
        tools.extend(["full", "balanced", "fast"].map(|m| format!("translate:{m}")));
        for tool in &tools {
            add(&format!("tool {tool}"), Case { tool, ..base() });
            add(
                &format!("tool {tool} on Series S"),
                Case { tool, console: "series-s", takes_console: true, ..base() },
            );
        }
        for o in &kind.launch_options {
            let values = o.choices.iter().map(|c| c.value.as_str()).chain(["zzz"]);
            for v in values {
                let mut c = base();
                c.player.options.insert(o.key.clone(), v.into());
                add(&format!("option {}={v}", o.key), c);
            }
        }
        for v in ["0.1.0", "0.7.6", "0.8.1", "0.9.0"] {
            let of_version = kinds.for_version(id, parse_ver(v)).unwrap();
            let mut c = Case { kind: &of_version, ..base() };
            c.player.options = every.clone();
            c.version = parse_ver(v);
            add(&format!("every option of every type, version {v}"), c);
        }
        for tool in ["preload", "translate:full", "reference"] {
            let mut c = Case { tool, ..base() };
            c.inst.options = every.clone();
            add(&format!("every option on the layer, {tool}"), c);
        }
        for m in ["off", "player"] {
            let mut c = base();
            c.player.mods = m.into();
            add(&format!("mods {m}"), c);
        }
        let mut c = base();
        c.inst.exe = "full\\layer.exe".into();
        add("FSR and XeSS beside the exe", c);

        for tool in ["play", "preload", "translate:full", "reference", "config"] {
            let mut c = Case { tool, ..base() };
            let p = kind.prefix().to_string();
            c.cfg.global_env = vec![
                GlobalVar { line: format!("{p}_LINES=global"), on: true },
                GlobalVar { line: format!("{p}_GLOBAL=1"), on: true },
            ];
            let i = &mut c.inst;
            i.exe = "full\\layer.exe".into();
            i.shader_replace = "C:\\replace".into();
            i.dlss_path = "C:\\dlss".into();
            i.streamline_dir = "C:\\streamline".into();
            i.sdl_path = "C:\\sdl".into();
            i.extra_env = vec![format!("{p}_LINES=own"), format!("{p}_RESOLUTION=line"), "OTHER=1".into()];
            i.found_env.insert(format!("{p}_LINES"), "found".into());
            i.found_env.insert(format!("{p}_FOUND"), "1".into());
            for f in ["FSR", "XeSS", "FrameWarp"] {
                i.file_dirs.insert(f.into(), format!("C:\\chosen\\{f}"));
            }
            i.args = vec!["--layer-arg".into()];
            i.game_args = vec!["-game-arg".into()];
            i.options.insert("resolution".into(), "1920x1080".into());
            c.player.options.insert("resolution".into(), "2560x1440".into());
            c.dlss5_env = vec![(format!("{p}_DLSS_PATH"), "C:\\dlss5".into())];
            add(&format!("everything set, {tool}"), c);
        }
    }
    out
}

/// Every place an option can go, for a type from a file, and the order they win in.
#[test]
fn an_added_type_sends_each_option_where_its_file_says() {
    let kinds = crate::layertypes::build(&[("x.json".into(), r#"{
        "format": 1, "id": "x", "label": "X", "extends": "larp-family", "prefixes": ["XXX"],
        "detect": { "exeNames": ["x.exe"] },
        "paths": { "mods": { "env": "XXX_MODS_DIR", "always": true } },
        "libraries": { "dlss": { "alsoEnv": ["XXX_DLSS_DIR"] } },
        "fixed": { "XXX_THREADS": "max", "XXX_HOME": "{exeDir}\\home" },
        "startRows": { "env": "XXX_ROWS", "join": ";", "force": "!" },
        "options": [
          { "key": "threads", "env": "XXX_THREADS", "label": "T", "choices": ["4"] },
          { "key": "depth", "to": "arg", "flag": "--depth", "label": "D", "choices": ["2"] },
          { "key": "skip", "to": "gameArg", "label": "S", "choices": ["-skip"] },
          { "key": "vignette", "to": "startRow", "label": "V", "choices": ["off"] },
          { "key": "grain", "to": "startRow", "label": "G", "choices": ["on"] },
          { "key": "fixes", "to": "append", "env": "XXX_FIXES", "label": "F", "choices": ["b"] }
        ] }"#.into())]);
    assert_eq!(kinds.problems, []);
    let t = tempfile::tempdir().unwrap();
    let root = Root { exe_dir: t.path().into(), root: t.path().into(), portable: true };
    let mut c = Case {
        kinds: &kinds,
        root: &root,
        kind: &kinds.kinds["x"],
        cfg: Config { game_dir: "G:\\Game".into(), game_exe_name: "game.exe".into(), ..Default::default() },
        inst: Install {
            kind: "x".into(),
            exe: "x\\x.exe".into(),
            dlss_path: "C:\\dlss".into(),
            extra_env: vec!["XXX_FIXES=a".into()],
            ..Default::default()
        },
        player: Player::default(),
        console: "",
        tool: "play",
        takes_console: false,
        version: None,
        dlss5_env: vec![],
    };
    let bare = c.line("bare");
    assert!(bare.contains("XXX_THREADS=max\n") && bare.contains("XXX_HOME={root}\\x\\home\n"), "{bare}");
    assert!(bare.contains("XXX_MODS_DIR={root}\\x\\mods\n") && !bare.contains("XXX_ROWS"), "{bare}");
    assert!(bare.contains("XXX_DLSS_PATH=C:\\dlss\n") && bare.contains("XXX_DLSS_DIR=C:\\dlss\n"), "{bare}");
    for (k, v) in [("threads", "4"), ("depth", "2"), ("skip", "-skip"), ("vignette", "off"), ("grain", "on"), ("fixes", "b")] {
        c.player.options.insert(k.into(), v.into());
    }
    let set = c.line("set");
    assert!(set.lines().next().unwrap().ends_with("--depth 2 -- -skip"), "{set}");
    assert!(set.contains("XXX_THREADS=4\n") && set.contains("XXX_FIXES=a,b\n"), "{set}");
    assert!(set.contains("XXX_ROWS=!vignette=off;!grain=on\n"), "{set}");
}

#[test]
fn every_type_starts_as_recorded() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/starts.txt");
    let now = starts();
    if std::env::var_os("UPDATE_STARTS").is_some() {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, &now).unwrap();
        return;
    }
    let was = std::fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
    if let Some((n, (a, b))) = was.lines().zip(now.lines()).enumerate().find(|(_, (a, b))| a != b) {
        panic!("line {}: recorded\n  {a}\nbut now\n  {b}\n(see starts.rs)", n + 1);
    }
    assert_eq!(was.lines().count(), now.lines().count(), "the lists differ in length");
}
