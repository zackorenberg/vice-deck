// On-screen text. English is built into the app (locales/en.json, bundled by Vite into the exe);
// every string the interface shows comes from there by key. The back end uses the same file
// (src-tauri/src/i18n.rs). Another language is one more file with the same keys.
import en from "../locales/en.json";

type Table = Record<string, string>;
let table: Table = en as Table;

/** Use another language's table; keys it lacks fall back to English. */
export function setLocale(extra: Table) {
  table = { ...(en as Table), ...extra };
}

/**
 * The text for `key`, with each `{name}` replaced by `vars.name`. `{name|one|other}` picks the
 * first form when `vars.name` is 1 and the second otherwise (forms may hold `{name}` too).
 * A missing key shows itself.
 */
export function t(key: string, vars?: Record<string, unknown>): string {
  const s = table[key] ?? key;
  return vars ? fill(s, vars) : s;
}

function fill(s: string, vars: Record<string, unknown>): string {
  let out = "";
  let i = 0;
  while (i < s.length) {
    const c = s[i];
    if (c !== "{") { out += c; i++; continue; }
    // Find the matching close brace (forms can nest {name}).
    let depth = 0, j = i;
    for (; j < s.length; j++) {
      if (s[j] === "{") depth++;
      else if (s[j] === "}" && --depth === 0) break;
    }
    if (j >= s.length) { out += s.slice(i); break; }
    const body = s.slice(i + 1, j);
    const bar = body.indexOf("|");
    const name = bar < 0 ? body : body.slice(0, bar);
    if (!/^[A-Za-z0-9_]+$/.test(name) || !(name in vars)) { out += s.slice(i, j + 1); i = j + 1; continue; }
    if (bar < 0) out += String(vars[name] ?? "");
    else {
      const forms = splitTop(body.slice(bar + 1));
      out += fill(Number(vars[name]) === 1 ? forms[0] : forms[forms.length - 1], vars);
    }
    i = j + 1;
  }
  return out;
}

/** Splits `a|b` at bars outside braces. */
function splitTop(s: string): string[] {
  const parts: string[] = [];
  let depth = 0, start = 0;
  for (let i = 0; i < s.length; i++) {
    if (s[i] === "{") depth++;
    else if (s[i] === "}") depth--;
    else if (s[i] === "|" && depth === 0) { parts.push(s.slice(start, i)); start = i + 1; }
  }
  parts.push(s.slice(start));
  return parts;
}
