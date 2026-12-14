//! On-screen text. English is built into the exe (`locales/en.json`, shared with the interface);
//! every message the launcher shows comes from there by key through [`tr!`]. Another language is
//! one more file with the same keys, laid over English by [`set_locale`].

use std::collections::HashMap;
use std::sync::RwLock;

const EN: &str = include_str!("../../locales/en.json");

static TABLE: RwLock<Option<HashMap<String, String>>> = RwLock::new(None);

fn english() -> HashMap<String, String> {
    serde_json::from_str(EN).expect("locales/en.json is a flat object of strings")
}

/// Use another language's table (a JSON object of key to text); keys it lacks stay English.
#[allow(dead_code)]
pub fn set_locale(json: &str) -> anyhow::Result<()> {
    let extra: HashMap<String, String> = serde_json::from_str(json)?;
    let mut t = english();
    t.extend(extra);
    *TABLE.write().unwrap() = Some(t);
    *KEPT.write().unwrap() = None;
    Ok(())
}

static KEPT: RwLock<Option<HashMap<String, &'static str>>> = RwLock::new(None);

/// The text for `key` as a `&'static str` (kept once per key and language), for the places that
/// hold text in `&str` fields. A key missing from the table shows itself.
pub fn t(key: &str) -> &'static str {
    if let Some(s) = KEPT.read().unwrap().as_ref().and_then(|k| k.get(key)) {
        return s;
    }
    let s: &'static str = Box::leak(text(key).into_boxed_str());
    KEPT.write()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(key.to_string(), s);
    s
}

/// The text for `key`; a key missing from the table shows itself.
pub fn text(key: &str) -> String {
    if let Some(t) = TABLE.read().unwrap().as_ref() {
        return t.get(key).cloned().unwrap_or_else(|| key.to_string());
    }
    let mut w = TABLE.write().unwrap();
    let t = w.get_or_insert_with(english);
    t.get(key).cloned().unwrap_or_else(|| key.to_string())
}

/// The text for `key` with each `{name}` replaced by its value. `{name|one|other}` picks the first
/// form when the value is 1 and the second otherwise (forms may hold `{name}` too). `{{` and `}}`
/// are literal braces.
pub fn fill(key: &str, vars: &[(&str, String)]) -> String {
    fill_text(&text(key), vars)
}

fn fill_text(s: &str, vars: &[(&str, String)]) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len() + 16);
    let mut i = 0;
    let mut plain = 0;
    while i < b.len() {
        match b[i] {
            b'{' if b.get(i + 1) == Some(&b'{') => {
                out.push_str(&s[plain..i + 1]);
                i += 2;
                plain = i;
            }
            b'}' if b.get(i + 1) == Some(&b'}') => {
                out.push_str(&s[plain..i + 1]);
                i += 2;
                plain = i;
            }
            b'{' => {
                // The matching close brace: forms can nest {name}.
                let mut depth = 0;
                let mut j = i;
                while j < b.len() {
                    match b[j] {
                        b'{' => depth += 1,
                        b'}' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                if j >= b.len() {
                    break;
                }
                let body = &s[i + 1..j];
                let (name, forms) = match body.find('|') {
                    Some(k) => (&body[..k], Some(&body[k + 1..])),
                    None => (body, None),
                };
                if let Some((_, v)) = vars.iter().find(|(n, _)| *n == name) {
                    out.push_str(&s[plain..i]);
                    match forms {
                        None => out.push_str(v),
                        Some(f) => {
                            let parts = split_top(f);
                            let pick = if v.trim() == "1" {
                                parts[0]
                            } else {
                                parts[parts.len() - 1]
                            };
                            out.push_str(&fill_text(pick, vars));
                        }
                    }
                    plain = j + 1;
                }
                i = j + 1;
            }
            _ => i += 1,
        }
    }
    out.push_str(&s[plain.min(s.len())..]);
    out
}

/// Splits `a|b` at bars outside braces.
fn split_top(s: &str) -> Vec<&str> {
    let mut parts = vec![];
    let (mut depth, mut start) = (0i32, 0);
    for (i, c) in s.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            '|' if depth == 0 => {
                parts.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
}

/// `tr!("key")` or `tr!("key", name = value, ...)`: the on-screen text for `key`, filled in.
#[macro_export]
macro_rules! tr {
    ($k:literal) => {
        $crate::i18n::t($k)
    };
    ($k:literal, $($n:ident = $v:expr),+ $(,)?) => {
        $crate::i18n::fill($k, &[$((stringify!($n), format!("{}", $v))),+])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_is_built_in_and_fills_names() {
        assert_eq!(t("no.such.key"), "no.such.key");
        assert_eq!(text("no.such.key"), "no.such.key");
        let any = english();
        assert!(any.len() > 100);
        assert_eq!(fill("no.such.{x}", &[("x", "1".into())]), "no.such.1");
        assert_eq!(fill_text("a {{x}} {y}", &[]), "a {x} {y}");
        let n = |v: &str| fill_text("{n|{n} save|{n} saves} kept", &[("n", v.into())]);
        assert_eq!(n("1"), "1 save kept");
        assert_eq!(n("3"), "3 saves kept");
        assert_eq!(n("0"), "0 saves kept");
    }
}
