//! Layer types as files: `defaults/layer-types/<id>.json`, built in, plus files a person adds.
//! A file says what it builds on (`extends`), which shared options it has, and what changes with
//! the layer's version. Everything is joined as JSON first and read into a `Kind` last.
use crate::kinds::{Kind, Kinds, Ver, has_since, parse_ver};
use anyhow::{Context, Result, bail};
use serde::Serialize;
use serde_json::{Map, Value};
use sha2::Digest;
use std::collections::BTreeMap;

const BASES: [(&str, &str); 1] = [(
    "larp-family",
    include_str!("../defaults/layer-types/larp-family.json"),
)];
const OPTIONS: &str = include_str!("../defaults/layer-types/options.json");
const TYPES: [(&str, &str); 9] = [
    ("darner", include_str!("../defaults/layer-types/darner.json")),
    ("larp", include_str!("../defaults/layer-types/larp.json")),
    (
        "larp-more-better",
        include_str!("../defaults/layer-types/larp-more-better.json"),
    ),
    ("mandy", include_str!("../defaults/layer-types/mandy.json")),
    ("minixs", include_str!("../defaults/layer-types/minixs.json")),
    ("tequila", include_str!("../defaults/layer-types/tequila.json")),
    ("victory", include_str!("../defaults/layer-types/victory.json")),
    (
        "victory-suspect",
        include_str!("../defaults/layer-types/victory-suspect.json"),
    ),
    ("vodka", include_str!("../defaults/layer-types/vodka.json")),
];

/// How long a chain of `extends` may be.
const DEEPEST: usize = 4;

/// What is wrong with an added file: it was left out (`error`), or something in it is unknown.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    pub file: String,
    pub error: bool,
    pub text: String,
}

/// An added file that is used.
#[derive(Clone, Debug, PartialEq)]
pub struct UsedFile {
    pub file: String,
    /// The type it adds or changes.
    pub id: String,
    pub changes_built_in: bool,
    pub sha: String,
}

/// Starts of names that belong to Windows, drivers and runtimes. A type can't have one of these
/// as its prefix: it could then set or clear variables that aren't the layer's.
const NOT_PREFIXES: [&str; 20] = [
    "APPDATA", "COMMONPROGRAMFILES", "COMSPEC", "COR", "CORECLR", "DOTNET", "JAVA", "NODE", "NVAPI", "OPENSSL",
    "PATH", "PROCESSOR", "PROGRAMFILES", "PYTHON", "RESHADE", "SDL", "SYSTEM", "USER", "VULKAN", "WINDOWS",
];

/// Whether a path stays in the folder it is about: no drive, no way up, and only a folder of the
/// layer's own in front (`{exeDir}\D3D12`).
fn stays_inside(p: &str) -> bool {
    let rest = ["{exeDir}", "{dataDir}", "{cacheDir}", "{layerDir}"].iter().find_map(|t| p.strip_prefix(t));
    let inner = match rest {
        Some(r) => r.strip_prefix(['\\', '/']).unwrap_or(r),
        None => p,
    };
    !inner.starts_with(['\\', '/'])
        && !inner.contains([':', '%', '{'])
        && inner.split(['\\', '/']).all(|part| part.trim() != "..")
}

/// The name a list entry goes by, for lists that are joined entry by entry.
fn name_of(v: &Value) -> Option<&str> {
    ["key", "use", "id", "value"]
        .iter()
        .find_map(|k| v.get(k).and_then(Value::as_str))
}

/// Lays `over` on `base`: objects field by field, lists of named things by name (`"remove": true`
/// drops one), `null` takes a field away, and anything else replaces what was there.
pub fn merge(base: &mut Value, over: &Value) {
    match (base, over) {
        (Value::Object(b), Value::Object(o)) => {
            for (k, v) in o {
                if v.is_null() {
                    b.remove(k);
                } else {
                    merge(b.entry(k.clone()).or_insert(Value::Null), v);
                }
            }
        }
        (Value::Array(b), Value::Array(o))
            if !b.is_empty() && !o.is_empty() && b.iter().chain(o).all(|x| name_of(x).is_some()) =>
        {
            for x in o {
                let at = b.iter().position(|y| name_of(y) == name_of(x));
                let remove = x.get("remove").and_then(Value::as_bool) == Some(true);
                match (at, remove) {
                    (Some(i), true) => {
                        b.remove(i);
                    }
                    (Some(i), false) => merge(&mut b[i], x),
                    (None, true) => {}
                    (None, false) => b.push(x.clone()),
                }
            }
        }
        // `"game": "NAME"` is short for `"game": { "env": "NAME" }`, on either side.
        (Value::Object(b), Value::String(s)) if b.contains_key("env") => {
            b.insert("env".into(), s.clone().into());
        }
        (b @ Value::String(_), Value::Object(o)) if o.contains_key("look") || o.contains_key("file") => {
            *b = serde_json::json!({ "env": b.take() });
            merge(b, over);
        }
        // An object laid on nothing still loses its nulls.
        (b, Value::Object(o)) => {
            *b = Value::Object(Map::new());
            merge(b, &Value::Object(o.clone()));
        }
        (b, o) => *b = o.clone(),
    }
}

/// Every text in `v`, the names of fields included, through `f`.
fn texts(v: &mut Value, f: &dyn Fn(&str) -> String) {
    match v {
        Value::String(s) => *s = f(s),
        Value::Array(a) => a.iter_mut().for_each(|x| texts(x, f)),
        Value::Object(o) => {
            *o = std::mem::take(o)
                .into_iter()
                .map(|(k, mut v)| {
                    texts(&mut v, f);
                    (f(&k), v)
                })
                .collect();
        }
        _ => {}
    }
}

/// `options` written short: `"rt"` for the shared option, `"off"` for a choice that is its own
/// label and value.
fn long_options(v: &mut Value) {
    let Some(list) = v.get_mut("options").and_then(Value::as_array_mut) else {
        return;
    };
    for o in list {
        if let Some(s) = o.as_str() {
            *o = serde_json::json!({ "use": s });
        }
        for c in o.get_mut("choices").and_then(Value::as_array_mut).into_iter().flatten() {
            if let Some(s) = c.as_str() {
                *c = serde_json::json!({ "value": s, "label": s, "env": s });
            }
        }
    }
}

fn parse(text: &str) -> Result<Value> {
    let mut v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))?;
    if !v.is_object() {
        bail!(tr!("layertypes.not_an_object"));
    }
    long_options(&mut v);
    Ok(v)
}

/// The full description behind `id`: its base, then its own file.
fn joined(id: &str, sources: &BTreeMap<String, Value>, depth: usize) -> Result<Value> {
    let own = sources
        .get(id)
        .with_context(|| tr!("layertypes.unknown_base", id = id))?;
    let mut out = match own.get("extends").and_then(Value::as_str) {
        Some(_) if depth >= DEEPEST => bail!(tr!("layertypes.extends_too_long", id = id)),
        Some(base) => joined(base, sources, depth + 1)?,
        None => Value::Object(Map::new()),
    };
    merge(&mut out, own);
    Ok(out)
}

/// A joined description for a layer of version `have` (None: the newest), as a `Kind`.
fn resolve(joined: &Value, library: &Value, have: Option<Ver>) -> Result<Kind> {
    let mut v = joined.clone();
    let changes = v
        .as_object_mut()
        .and_then(|o| o.remove("versions"))
        .and_then(|x| x.as_array().cloned())
        .unwrap_or_default();
    for c in changes {
        let text = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("");
        let before = match (parse_ver(text("before")), have) {
            (Some(b), Some(h)) => h < b,
            (Some(_), None) => false,
            (None, _) => true,
        };
        if !before || !has_since(text("since"), have) {
            continue;
        }
        if let Some(set) = c.get("set") {
            let mut set = set.clone();
            long_options(&mut set);
            merge(&mut v, &set);
        }
        if let Some(r) = c.get("renamePrefix") {
            let part = |k: &str| r.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            let (from, to) = (part("from"), part("to"));
            if from.is_empty() || to.is_empty() {
                bail!(tr!("layertypes.rename_needs_both"));
            }
            let (was, now) = (format!("{from}_"), format!("{to}_"));
            texts(&mut v, &|s| s.replace(&was, &now));
            let mut p: Vec<Value> = v["prefixes"].as_array().cloned().unwrap_or_default();
            p.retain(|x| x.as_str() != Some(&to));
            p.insert(0, Value::String(to));
            v["prefixes"] = Value::Array(p);
        }
    }
    // Shared options, with what this type changes about them.
    let mut options = vec![];
    for o in v.get("options").and_then(Value::as_array).into_iter().flatten() {
        let mut full = Value::Object(Map::new());
        if let Some(name) = o.get("use").and_then(Value::as_str) {
            // A file can also name one the type below it defines itself.
            full = match library.get(name) {
                Some(l) => l.clone(),
                None if o.get("key").and_then(Value::as_str) == Some(name) => full,
                None => bail!(tr!("layertypes.unknown_option", name = name)),
            };
        }
        merge(&mut full, o);
        let f = full.as_object_mut().unwrap();
        f.remove("use");
        options.push(full);
    }
    let prefix = v
        .pointer("/prefixes/0")
        .and_then(Value::as_str)
        .unwrap_or("LARP")
        .to_string();
    let o = v.as_object_mut().unwrap();
    o.remove("options");
    o.insert("launchOptions".into(), Value::Array(options));
    texts(&mut v, &|s| s.replace("{prefix}", &prefix));
    let mut k: Kind = serde_json::from_value(v)?;
    // The mods folder can be named with the other folders.
    if let Some(m) = k.paths.get("mods") {
        let mods = k.mods.get_or_insert_default();
        mods.dir_env = Some(m.env.clone());
        mods.always |= m.always;
    }
    Ok(k)
}

/// Checks that need the finished type; an error leaves the file out.
fn check(id: &str, k: &Kind) -> Result<()> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        bail!(tr!("layertypes.bad_id", id = id));
    }
    if k.label.trim().is_empty() || k.play.is_empty() || k.detect.exe_names.is_empty() {
        bail!(tr!("layertypes.needs_label_play_exe"));
    }
    let name = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if k.prefixes.is_empty() || !k.prefixes.iter().all(|p| p.len() >= 3 && name(p)) {
        bail!(tr!("layertypes.needs_prefix"));
    }
    if let Some(p) = k.prefixes.iter().find(|p| NOT_PREFIXES.contains(&p.to_ascii_uppercase().as_str())) {
        bail!(tr!("layertypes.reserved_prefix", name = p));
    }
    if let Some(n) = k.detect.exe_names.iter().find(|n| !n.to_lowercase().ends_with(".exe") || n.contains(['\\', '/', ':'])) {
        bail!(tr!("layertypes.bad_exe_name", name = n));
    }
    let looks = k.paths.values().flat_map(|p| &p.look).chain(k.libraries.values().flat_map(|l| &l.look));
    if let Some(p) = looks.clone().find(|p| !p.starts_with("{layerDir}") && !p.starts_with("{exeDir}")) {
        bail!(tr!("layertypes.bad_look", path = p));
    }
    // `*` alone would make any folder part of a layer.
    if let Some(p) = k.detect.exe_folders.iter().find(|p| p.is_empty() || p.starts_with(['*', '{'])) {
        bail!(tr!("layertypes.bad_exe_folder", path = p));
    }
    let places = k.libraries.values().filter_map(|l| l.place.as_ref())
        .chain(k.paths.values().filter_map(|p| p.file.as_ref()))
        .chain(k.settings_list.iter().map(|s| &s.path))
        .chain(k.console_profiles.iter().map(|c| &c.settings_file))
        .chain(&k.detect.markers)
        .chain(&k.detect.exe_folders)
        .chain(&k.detect.settings_scripts)
        .chain(k.libraries.values().map(|l| &l.look_for))
        .chain(looks)
        .chain([&k.default_data]);
    if let Some(p) = places.into_iter().find(|p| !stays_inside(p)) {
        bail!(tr!("layertypes.path_leaves_layer", path = p));
    }
    let ours = |v: &str| k.prefixes.iter().any(|p| v.to_ascii_uppercase().starts_with(&format!("{}_", p.to_ascii_uppercase())));
    let by_profile = k.console_profiles.iter().flat_map(|c| c.env.keys()).map(String::as_str);
    for v in k.variables().into_iter().chain(by_profile) {
        if !name(v) || !ours(v) {
            bail!(tr!("layertypes.foreign_variable", name = v));
        }
    }
    let patterns = k.progress.iter().map(|r| &r.pattern).chain(k.preload.iter().chain(k.prepare_commands.values()).flat_map(|p| &p.done_regex));
    for p in patterns {
        regex::Regex::new(p).with_context(|| tr!("layertypes.bad_pattern", pattern = p))?;
    }
    for p in k.libraries.values().filter_map(|l| l.place.as_deref()) {
        if crate::libraries::place_dir(p, std::path::Path::new("x")).is_none() {
            bail!(tr!("layertypes.place_outside", place = p));
        }
    }
    for a in k.commands() {
        let mut rest = a.as_str();
        while let Some(i) = rest.find('{') {
            let Some(n) = rest[i..].find('}') else { break };
            let token = &rest[i..=i + n];
            if !crate::kinds::PLACEHOLDERS.contains(&token) {
                bail!(tr!("layertypes.unknown_placeholder", token = token));
            }
            rest = &rest[i + n + 1..];
        }
    }
    Ok(())
}

/// Fields of a file that nothing reads, such as a misspelled one.
fn unknown_fields(v: &Value, k: &Kind) -> Vec<String> {
    let mut known: Vec<String> = ["format", "id", "extends", "versions", "options", "$schema", "_note"]
        .map(String::from)
        .to_vec();
    if let Ok(Value::Object(o)) = serde_json::to_value(k) {
        known.extend(o.keys().filter(|f| *f != "launchOptions").cloned());
    }
    let mut out: Vec<String> = v
        .as_object()
        .into_iter()
        .flat_map(|o| o.keys())
        .filter(|f| !known.contains(f))
        .cloned()
        .collect();
    // The blocks with a fixed set of fields of their own.
    let fields_of = |v: serde_json::Result<Value>| -> Vec<String> {
        v.ok().and_then(|v| Some(v.as_object()?.keys().cloned().collect())).unwrap_or_default()
    };
    for (block, fields) in [
        ("detect", fields_of(serde_json::to_value(crate::kinds::Detect::default()))),
        ("preload", fields_of(serde_json::to_value(crate::kinds::Preload::default()))),
        ("mods", fields_of(serde_json::to_value(crate::kinds::ModsSupport::default()))),
        ("startRows", fields_of(serde_json::to_value(crate::kinds::StartRows::default()))),
        ("settingsList", fields_of(serde_json::to_value(crate::kinds::SettingsList::default()))),
        ("nvProfileCheck", fields_of(serde_json::to_value(crate::kinds::NvProfileCheck::default()))),
    ] {
        for f in v.get(block).and_then(Value::as_object).into_iter().flat_map(|o| o.keys()) {
            if !fields.contains(f) {
                out.push(format!("{block}.{f}"));
            }
        }
    }
    let mut fields: Vec<String> = ["use", "remove"].map(String::from).to_vec();
    if let Ok(Value::Object(o)) = serde_json::to_value(crate::kinds::LaunchOption::default()) {
        fields.extend(o.keys().cloned());
    }
    for o in v.get("options").and_then(Value::as_array).into_iter().flatten() {
        for f in o.as_object().into_iter().flat_map(|o| o.keys()) {
            if !fields.contains(f) {
                out.push(format!("options.{}.{f}", name_of(o).unwrap_or("?")));
            }
        }
    }
    out
}

/// The built-in types with `added` (file name, text) laid over them, in the order given. A file
/// that can't be used is left out whole and named in `problems`; the others are not affected.
pub fn build(added: &[(String, String)]) -> Kinds {
    let library = serde_json::from_str::<Value>(OPTIONS).unwrap();
    let mut sources: BTreeMap<String, Value> = BASES
        .iter()
        .chain(&TYPES)
        .map(|(id, t)| (id.to_string(), parse(t).unwrap()))
        .collect();
    let mut out = Kinds::default();
    for (id, _) in TYPES {
        let j = joined(id, &sources, 0).unwrap();
        out.kinds.insert(id.into(), resolve(&j, &library, None).unwrap());
        out.joined.insert(id.into(), j);
    }
    for (file, text) in added {
        let mut problem = |error: bool, text: String| {
            out.problems.push(Problem { file: file.clone(), error, text })
        };
        let one = || -> Result<(String, Value, Value, Kind)> {
            let v = parse(text)?;
            if v.get("format").and_then(Value::as_u64) != Some(1) {
                bail!(tr!("layertypes.unknown_format"));
            }
            let id = v.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            if BASES.iter().any(|(b, _)| *b == id) {
                bail!(tr!("layertypes.bad_id", id = id));
            }
            let mut with = sources.clone();
            // A type that is there already keeps what the file doesn't mention.
            let whole = match with.get(&id) {
                Some(was) => {
                    let mut w = was.clone();
                    merge(&mut w, &v);
                    w
                }
                None => v.clone(),
            };
            with.insert(id.clone(), whole.clone());
            let j = joined(&id, &with, 0)?;
            let k = resolve(&j, &library, None)?;
            check(&id, &k)?;
            // Each version's changes have to work too.
            for c in j.get("versions").and_then(Value::as_array).into_iter().flatten() {
                for at in ["before", "since"] {
                    if let Some((a, b, p)) = c.get(at).and_then(Value::as_str).and_then(parse_ver) {
                        let old = if at == "since" { (a, b, p) } else { just_before((a, b, p)) };
                        check(&id, &resolve(&j, &library, Some(old))?)?;
                    }
                }
            }
            Ok((id, whole, j, k))
        };
        match one() {
            Ok((id, whole, j, k)) => {
                let v = parse(text).unwrap_or_default();
                for f in unknown_fields(&v, &k) {
                    problem(false, tr!("layertypes.unknown_field", field = f));
                }
                // Two files about one type: the later one wins where both say something.
                if let Some(first) = out.added.get(&id) {
                    problem(false, tr!("layertypes.also_in", id = id, file = first));
                }
                out.files.push(UsedFile {
                    file: file.clone(),
                    id: id.clone(),
                    changes_built_in: TYPES.iter().any(|(t, _)| *t == id),
                    sha: crate::util::hex(&sha2::Sha256::digest(text)),
                });
                sources.insert(id.clone(), whole);
                out.kinds.insert(id.clone(), k);
                out.joined.insert(id.clone(), j);
                out.added.insert(id, file.clone());
            }
            Err(e) => problem(true, format!("{e:#}")),
        }
    }
    out
}

fn just_before((a, b, p): Ver) -> Ver {
    match (a, b, p) {
        (a, b, p) if p > 0 => (a, b, p - 1),
        (a, b, _) if b > 0 => (a, b - 1, u32::MAX),
        (a, _, _) => (a.saturating_sub(1), u32::MAX, u32::MAX),
    }
}

impl Kinds {
    /// The layer types that ship with Vice Deck.
    pub fn built_in() -> Kinds {
        build(&[])
    }

    /// A type as a layer of version `have` needs it: with that version's changes.
    /// The launch options of a layer of version `have`, when its type says that versions differ.
    pub fn options_of_version(&self, id: &str, have: Option<Ver>) -> Option<Vec<crate::kinds::LaunchOption>> {
        have.filter(|_| self.joined.get(id).is_some_and(|j| j.get("versions").is_some()))
            .and_then(|_| self.for_version(id, have))
            .map(|k| k.launch_options)
    }

    pub fn for_version(&self, id: &str, have: Option<Ver>) -> Option<Kind> {
        let newest = self.kinds.get(id)?;
        let Some(j) = self.joined.get(id).filter(|j| have.is_some() && j.get("versions").is_some())
        else {
            return Some(newest.clone());
        };
        let library = serde_json::from_str::<Value>(OPTIONS).ok()?;
        resolve(j, &library, have).ok()
    }

    /// The console profiles a layer is offered: its type's own, as its version has them. A type
    /// without any borrows another's from before that type's version changes: what a new release
    /// of one layer changes is not for the others.
    pub fn console_profiles_for(&self, id: &str, have: Option<Ver>) -> Vec<crate::kinds::ConsoleProfile> {
        let own = self.for_version(id, have).map(|k| k.console_profiles).unwrap_or_default();
        if !own.is_empty() {
            return own;
        }
        let lender = self.kinds.iter().find(|(_, k)| !k.console_profiles.is_empty());
        let mut lent = lender.and_then(|(l, _)| self.for_version(l, Some((0, 0, 0)))).map(|k| k.console_profiles).unwrap_or_default();
        lent.iter_mut().for_each(|p| p.options.clear());
        lent
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUSPECT: &str = r#"{
      "format": 1, "id": "suspect-copy", "label": "Victory Suspect", "extends": "larp-family",
      "detect": { "exeNames": ["victory-suspect.exe", "bogdy.exe"], "prefixInExe": "SUSPECT" },
      "processNames": ["suspect-copy", "bogdy"],
      "prefixes": ["SUSPECT", "VICTORY", "BOGDY"],
      "versions": [{ "before": "1.1.0", "renamePrefix": { "from": "SUSPECT", "to": "BOGDY" } }],
      "paths": { "mods": { "env": "SUSPECT_MODS_DIR", "always": true }, "cache": "SUSPECT_CACHE_DIR" },
      "fixed": { "SUSPECT_PRELOAD_THREADS": "max" },
      "startRows": { "env": "VICTORY_F10_START", "join": ";" },
      "options": ["resolution", { "key": "vignette", "label": "Vignette", "to": "startRow", "choices": ["off", "on"] }]
    }"#;

    fn one(text: &str) -> Kinds {
        build(&[("a.json".into(), text.into())])
    }

    /// docs\\LAYER-TYPES.md is what people write files by: every field has to be in it.
    #[test]
    fn the_guide_has_every_field() {
        use crate::kinds as k;
        let guide = include_str!("../../docs/LAYER-TYPES.md");
        fn of<T: Default + Serialize>() -> Vec<String> {
            serde_json::to_value(T::default()).unwrap().as_object().unwrap().keys().cloned().collect()
        }
        let fields = [
            of::<Kind>(), of::<k::Detect>(), of::<k::PathVar>(), of::<k::Library>(), of::<k::Preload>(), of::<k::PreloadMode>(),
            of::<k::ModsSupport>(), of::<k::StartRows>(), of::<k::SettingsList>(), of::<k::LaunchOption>(), of::<k::OptionChoice>(),
            of::<k::CustomValue>(), of::<k::ConsoleProfile>(), of::<k::QualityPreset>(), of::<k::TranslateCapabilities>(), of::<k::ProgressRule>(),
            of::<k::NvProfileCheck>(),
        ];
        let missing: Vec<String> = fields
            .concat()
            .into_iter()
            .filter(|f| f != "launchOptions" && !guide.contains(&format!("`{f}`")))
            .collect();
        assert_eq!(missing, Vec::<String>::new());
        // A name written another way in the built-in files would be read as nothing.
        let ps5 = &Kinds::built_in().kinds["larp-more-better"].console_profiles[0];
        assert_eq!(ps5.min_vram_gib, 12.0);
        // Its example works as it stands.
        let example = guide.split("```json").nth(1).unwrap().split("```").next().unwrap();
        let made = one(example);
        assert_eq!(made.problems, []);
        assert_eq!(made.kinds["my-layer"].paths["game"].env, "MYLAYER_GAME_DIR");
    }

    #[test]
    fn one_file_adds_a_type() {
        let k = one(SUSPECT);
        assert_eq!(k.problems, []);
        let s = &k.kinds["suspect-copy"];
        assert_eq!(s.prefix(), "SUSPECT");
        assert_eq!(s.paths["game"].env, "SUSPECT_GAME_DIR");
        assert_eq!(s.paths["cache"].look, ["{exeDir}/cache"], "naming the variable keeps the rest");
        assert_eq!(s.libraries["dlss"].env.as_deref(), Some("SUSPECT_DLSS_PATH"));
        assert_eq!(s.launch_options[0].env.as_deref(), Some("SUSPECT_RESOLUTION"));
        assert_eq!(s.mods.as_ref().unwrap().dir_env.as_deref(), Some("SUSPECT_MODS_DIR"));
        assert_eq!(k.kinds.len(), TYPES.len() + 1);
        // An older one goes by its former prefix, in every name.
        let old = k.for_version("suspect-copy", Some((1, 0, 9))).unwrap();
        assert_eq!(old.prefixes, ["BOGDY", "SUSPECT", "VICTORY"]);
        assert_eq!(old.paths["game"].env, "BOGDY_GAME_DIR");
        assert!(old.fixed.contains_key("BOGDY_PRELOAD_THREADS"));
        assert_eq!(k.for_version("suspect-copy", Some((1, 2, 0))).unwrap().prefix(), "SUSPECT");
    }

    #[test]
    fn a_file_for_a_built_in_type_changes_only_what_it_lists() {
        let was = Kinds::built_in();
        let k = one(r#"{ "format": 1, "id": "vodka", "preload": { "doneLine": "all done" },
            "options": [{ "use": "tearing", "remove": true }, { "use": "vsync", "label": "V" }] }"#);
        // `vsync` is VODKA's own option, not a shared one, but goes by the same name.
        assert_eq!(k.problems, []);
        let (a, b) = (&was.kinds["vodka"], &k.kinds["vodka"]);
        assert_eq!(b.preload.as_ref().unwrap().done_line, ["all done"]);
        assert_eq!(b.preload.as_ref().unwrap().settle_seconds, 60);
        assert_eq!(b.launch_options.len(), a.launch_options.len() - 1);
        assert_eq!(b.launch_options.iter().find(|o| o.key == "vsync").unwrap().label, "V");
        assert_eq!(b.quality_presets.len(), 4);
        assert_eq!(k.kinds["larp"].launch_options.len(), was.kinds["larp"].launch_options.len());
    }

    #[test]
    fn a_broken_file_is_left_out_with_its_reason_and_harms_nothing_else() {
        let ok = r#""format": 1, "id": "x", "label": "X", "detect": { "exeNames": ["x.exe"] }"#;
        for (text, says) in [
            ("{ not json".to_string(), "line 1"),
            (format!("{{ {ok}, \"extends\": \"nothing\" }}"), "nothing"),
            (format!("{{ {ok}, \"extends\": \"x\" }}"), "x"),
            (format!("{{ {ok}, \"extends\": \"larp-family\", \"progress\": [{{ \"pattern\": \"(\" }}] }}"), "("),
            (format!("{{ {ok}, \"extends\": \"larp-family\", \"play\": [\"{{nope}}\"] }}"), "{nope}"),
            (format!("{{ {ok}, \"extends\": \"larp-family\", \"fixed\": {{ \"PATH\": \"x\" }} }}"), "PATH"),
            (format!("{{ {ok}, \"extends\": \"larp-family\", \"options\": [\"nope\"] }}"), "nope"),
            (r#"{ "format": 2, "id": "x" }"#.into(), "1"),
            (format!("{{ {ok}, \"extends\": \"larp-family\", \"prefixes\": [\"PATH\"] }}"), "PATH"),
            (format!("{{ {ok}, \"extends\": \"larp-family\", \"consoleProfiles\": [{{ \"id\": \"p\", \"env\": {{ \"PATHEXT\": \"x\" }} }}] }}"), "PATHEXT"),
            (format!("{{ {ok}, \"extends\": \"larp-family\", \"libraries\": {{ \"d3d12\": {{ \"place\": \"{{exeDir}}\\\\..\\\\x\" }} }} }}"), ".."),
            (format!("{{ {ok}, \"extends\": \"larp-family\", \"defaultData\": \"C:\\\\Windows\" }}"), "Windows"),
            (r#"{ "format": 1, "id": "x", "label": "X", "extends": "larp-family", "detect": { "exeNames": ["..\\cmd.exe"] } }"#.into(), "cmd.exe"),
            (format!("{{ {ok}, \"extends\": \"larp-family\", \"paths\": {{ \"cache\": {{ \"look\": [\"C:/x\"] }} }} }}"), "C:/x"),
            (format!("{{ {ok}, \"extends\": \"larp-family\", \"paths\": {{ \"cache\": {{ \"look\": [\"{{layerDir}}/../x\"] }} }} }}"), "/../x"),
            (r#"{ "format": 1, "id": "x", "label": "X", "extends": "larp-family", "detect": { "exeNames": ["x.exe"], "exeFolders": ["*/bin"] } }"#.into(), "*/bin"),
        ] {
            let k = build(&[("bad.json".into(), text.clone()), ("good.json".into(), SUSPECT.into())]);
            assert_eq!(k.problems.len(), 1, "{text}");
            assert!(k.problems[0].error && k.problems[0].text.contains(says), "{text}: {:?}", k.problems);
            assert!(!k.kinds.contains_key("x"));
            assert!(k.kinds.contains_key("suspect-copy"));
        }
        // A misspelled field is named, and the rest of the file is used.
        let k = one(&format!("{{ {ok}, \"extends\": \"larp-family\", \"lable\": \"Y\", \"options\": [{{ \"use\": \"rt\", \"sinse\": \"1.0.0\" }}] }}"));
        assert!(k.kinds.contains_key("x"));
        assert_eq!(k.problems.iter().filter(|p| !p.error).count(), 2, "{:?}", k.problems);
        // So is one inside a block, and a second file about the same type.
        let k = build(&[
            ("a.json".into(), SUSPECT.into()),
            ("b.json".into(), r#"{ "format": 1, "id": "suspect-copy", "detect": { "marker": ["x"] } }"#.into()),
        ]);
        let said: Vec<&str> = k.problems.iter().map(|p| p.text.as_str()).collect();
        assert!(said.len() == 2 && said[0].contains("detect.marker") && said[1].contains("a.json"), "{said:?}");
    }

    #[test]
    fn built_in_types_keep_zacs_rules() {
        let k = Kinds::built_in();
        for (id, kind) in &k.kinds {
            check(id, kind).unwrap();
            // The list of add-ons someone owns is a plain field: no choices to pick from, no
            // default and nothing that fills it in.
            for o in kind.launch_options.iter().filter(|o| o.key.contains("owned")) {
                assert!(o.choices.is_empty() && o.custom.is_some(), "{id}");
            }
            let filled = kind.fixed.keys().chain(kind.console_profiles.iter().flat_map(|c| c.env.keys()));
            assert!(filled.into_iter().all(|v| !v.contains("OWNED")), "{id}");
            // Consoles are Series X and Series S.
            assert!(kind.console_profiles.iter().all(|c| ["series-x", "series-s"].contains(&c.console.as_str())));
        }
    }
}
