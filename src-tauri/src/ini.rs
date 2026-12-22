//! settings.ini: the schema read from a layer's own comment blocks (spec 6.2), writing the effective
//! values into that template (6.4), and reading back what the game changed (F10).
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyInfo {
    pub key: String,
    pub section: String,
    pub label: String,
    pub description: String,
    /// Allowed values; empty when the layer gives none or a range (see `values_text`).
    pub values: Vec<String>,
    pub values_text: String,
    pub takes_effect: String,
    /// The environment variable that wins over the file, when named.
    pub env: Option<String>,
    /// Value in the template the schema came from.
    pub template_value: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Schema {
    pub version: u32,
    pub install_id: String,
    pub exe_sha256: String,
    pub source: String,
    pub sections: Vec<String>,
    pub keys: Vec<KeyInfo>,
    /// The template file itself, comments and all.
    pub template: String,
}

fn split_kv(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    if t.is_empty() || t.starts_with(';') || t.starts_with('#') || t.starts_with('[') {
        return None;
    }
    let (k, v) = t.split_once('=')?;
    Some((k.trim().to_string(), v.trim().to_string()))
}

fn parse_comment(lines: &[String], info: &mut KeyInfo) {
    // First line: "<Label>. <description>"; a later line: "Values: a, b. Takes effect .... LARP_X wins over it."
    let mut first = true;
    for l in lines {
        if let Some(rest) = l.strip_prefix("Values:") {
            let rest = rest.trim();
            let (vals, tail) = match rest.find(". Takes effect") {
                Some(i) => (&rest[..i], &rest[i + 2..]),
                None => (rest.trim_end_matches('.'), ""),
            };
            info.values_text = vals.to_string();
            let list: Vec<String> = vals.split(", ").map(|s| s.trim().to_string()).collect();
            if !list.iter().any(|v| v.contains(" to ")) {
                info.values = list;
            }
            let mut effect = tail.to_string();
            if let Some(i) = tail.find(" wins over it") {
                let head = &tail[..i];
                if let Some(var) = head.split_whitespace().last().filter(|w| is_layer_var(w)) {
                    info.env = Some(var.to_string());
                    effect = head[..head.len() - var.len()].trim().to_string();
                }
            }
            info.takes_effect = effect.trim().trim_end_matches('.').to_string();
        } else if first {
            first = false;
            match l.find(". ") {
                Some(i) => {
                    info.label = l[..i].to_string();
                    info.description = l[i + 2..].to_string();
                }
                None => info.label = l.trim_end_matches('.').to_string(),
            }
        } else {
            if !info.description.is_empty() {
                info.description.push(' ');
            }
            info.description.push_str(l);
        }
    }
}

/// The key takes `default` (its listed values or its values text name it).
pub fn allows_default(info: &KeyInfo) -> bool {
    info.values.iter().any(|v| v == "default")
        || info.values_text.split(',').any(|v| v.trim() == "default")
}

/// Every key of the file, whatever it is: a key before the first `[section]` is in section "",
/// listed first.
pub fn parse_schema(text: &str) -> (Vec<String>, Vec<KeyInfo>) {
    let mut sections = vec![];
    let mut keys = vec![];
    let mut section = String::new();
    let mut comment: Vec<String> = vec![];
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_string();
            sections.push(section.clone());
            comment.clear();
        } else if let Some(c) = line.strip_prefix(';').or_else(|| line.strip_prefix('#')) {
            comment.push(c.trim().to_string());
        } else if line.is_empty() {
            comment.clear();
        } else if let Some((k, v)) = split_kv(line) {
            let mut info = KeyInfo {
                key: k,
                section: section.clone(),
                template_value: v,
                ..Default::default()
            };
            parse_comment(&comment, &mut info);
            if info.label.is_empty() {
                info.label = info.key.clone();
            }
            keys.push(info);
            comment.clear();
        }
    }
    if keys.iter().any(|k| k.section.is_empty()) {
        sections.insert(0, String::new());
    }
    (sections, keys)
}

/// The template with each key's value set to `values[key]`, or `default` when the key is absent and
/// takes `default`; else the file's own value stays. Keys not in the template are not written.
pub fn render(schema: &Schema, values: &BTreeMap<String, String>) -> String {
    let allowed: BTreeMap<&str, &KeyInfo> =
        schema.keys.iter().map(|k| (k.key.as_str(), k)).collect();
    let mut out = String::new();
    for raw in schema.template.lines() {
        if let Some((k, _)) = split_kv(raw) {
            if let Some(info) = allowed.get(k.as_str()) {
                let v = match values.get(&k) {
                    Some(v) => v.clone(),
                    None if allows_default(info) => "default".into(),
                    None => info.template_value.clone(),
                };
                out.push_str(&format!("{k} = {v}\r\n"));
                continue;
            }
        }
        out.push_str(raw);
        out.push_str("\r\n");
    }
    out
}

pub fn read_values(text: &str) -> BTreeMap<String, String> {
    text.lines().filter_map(split_kv).collect()
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub key: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

pub fn diff(before: &str, after: &str) -> Vec<Change> {
    let a = read_values(before);
    let b = read_values(after);
    let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter()
        .filter(|k| a.get(*k) != b.get(*k))
        .map(|k| Change {
            key: k.clone(),
            before: a.get(k).cloned(),
            after: b.get(k).cloned(),
        })
        .collect()
}

/// A layer's environment variable as settings.ini's comments name it: `LARP_X`, `VODKA_X`,
/// `DARNER_X`, `LEONIDA_X`... (capitals, digits and `_`, with a prefix before the first `_`).
fn is_layer_var(w: &str) -> bool {
    let Some((head, rest)) = w.split_once('_') else {
        return false;
    };
    head.len() >= 3
        && !rest.is_empty()
        && head.chars().all(|c| c.is_ascii_uppercase())
        && rest
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_is_read_and_one_without_a_default_keeps_the_files_value() {
        let text = "; A layer's file.\r\nfree_text = a,b,c\r\n\r\n[picture]\r\n; Cap. Frame cap.\r\n; Values: default, 30, 60.\r\nframe_rate = 30\r\n; Scale.\r\n; Values: default, 50 to 100.\r\nscale = 80\r\n; Range only.\r\n; Values: 0 to 9.\r\nlevel = 4\r\n";
        let (sections, keys) = parse_schema(text);
        assert_eq!(sections, ["", "picture"]);
        assert_eq!(
            keys.iter()
                .map(|k| (k.section.as_str(), k.key.as_str()))
                .collect::<Vec<_>>(),
            [
                ("", "free_text"),
                ("picture", "frame_rate"),
                ("picture", "scale"),
                ("picture", "level")
            ]
        );
        let schema = Schema {
            sections,
            keys,
            template: text.into(),
            ..Default::default()
        };
        let out = render(&schema, &BTreeMap::new());
        let v = read_values(&out);
        assert_eq!(v["free_text"], "a,b,c");
        assert_eq!(v["frame_rate"], "default");
        assert_eq!(v["scale"], "default");
        assert_eq!(v["level"], "4");
        let set: BTreeMap<String, String> = [("free_text".to_string(), "x".to_string())].into();
        assert_eq!(read_values(&render(&schema, &set))["free_text"], "x");
    }
    const SAMPLE: &str = "; header\r\n\r\n; Settings whose effect was read.\r\n[picture]\r\n\r\n; Frame-rate cap. Frames a second the title aims for.\r\n; Values: default, 20, 30, 40, 60. Takes effect at once. LARP_FRAME_RATE wins over it.\r\nframe_rate = 60\r\n\r\n; Upscaler mode. Render size, 0.5 etc.\r\n; Values: default, native, quality, balanced. Takes effect at once: the title makes its renderer's resources again. LARP_UPSCALER_SCALE wins over it.\r\nupscaler_mode = balanced\r\n\r\n[untested]\r\n; Gamma. Something.\r\n; Values: default, 0 to 30. Takes effect at once.\r\ngamma = default\r\n";

    #[test]
    fn schema_and_render() {
        let (sections, keys) = parse_schema(SAMPLE);
        assert_eq!(sections, vec!["picture", "untested"]);
        assert_eq!(keys.len(), 3);
        assert_eq!(keys[0].label, "Frame-rate cap");
        assert_eq!(keys[0].values, vec!["default", "20", "30", "40", "60"]);
        assert_eq!(keys[0].env.as_deref(), Some("LARP_FRAME_RATE"));
        assert!(is_layer_var("DARNER_FRAME_RATE") && is_layer_var("LEONIDA_RT"));
        assert!(!is_layer_var("Frames") && !is_layer_var("A_B") && !is_layer_var("LARP_"));
        assert_eq!(keys[0].takes_effect, "Takes effect at once");
        assert!(keys[1].takes_effect.contains("renderer's resources again"));
        assert!(keys[2].values.is_empty());
        assert_eq!(keys[2].values_text, "default, 0 to 30");
        assert!(keys[2].env.is_none());
        let schema = Schema {
            keys,
            template: SAMPLE.into(),
            ..Default::default()
        };
        let mut v = BTreeMap::new();
        v.insert("upscaler_mode".to_string(), "quality".to_string());
        v.insert("not_a_key".to_string(), "x".to_string());
        let out = render(&schema, &v);
        assert!(out.contains("upscaler_mode = quality"));
        assert!(out.contains("frame_rate = default"));
        assert!(!out.contains("not_a_key"));
        assert!(out.contains("; Frame-rate cap."));
        let d = diff(
            &out,
            &out.replace("frame_rate = default", "frame_rate = 30"),
        );
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].after.as_deref(), Some("30"));
    }

    #[test]
    fn the_keys_new_in_vodka_0_9_0_are_read() {
        let (_, keys) = parse_schema(include_str!("../testdata/vodka-0.9.0-new-settings.ini"));
        assert_eq!(keys.len(), 14);
        assert!(keys.iter().all(|k| k.section == "picture" && k.values.len() > 2 && k.values[0] == "default" && !k.label.is_empty() && !k.description.is_empty()));
        let of = |key: &str| keys.iter().find(|k| k.key == key).unwrap();
        assert_eq!(of("color_filter").values, ["default", "0%", "25%", "50%", "75%", "100%"]);
        assert_eq!(of("texture_sharpness").env.as_deref(), Some("LARP_SECONDARY_MIP_BIAS"));
        assert_eq!(of("neural_rendering_preset").values, ["default", "auto", "A", "B"]);
        assert_eq!(of("neural_rendering_passes").env, None);
    }
}
