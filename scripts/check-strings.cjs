// Lists on-screen text that isn't taken from the locale file (locales/en.json): string and template
// literals with words in them in the interface (outside tr(...)) and in the back end (outside
// tr!(...), test modules and log lines) that aren't ids, classes, keys, paths or commands.
// Runs as part of `pnpm build`, so a release can't be built with text left in the code.
// Also checks that every key used by the interface and the back end is in locales/en.json, and
// that every key there is used. Exit code 1 when something is found.
// Usage: node scripts/check-strings.cjs
const path = require("path");
const fs = require("fs");
const root = path.join(__dirname, "..");
const ts = require(path.join(root, "node_modules", "typescript"));
const en = JSON.parse(fs.readFileSync(path.join(root, "locales", "en.json"), "utf8"));

// Literals that are code, not text: one per line in scripts/strings-allowed.txt, or matched here.
const allowed = new Set(fs.readFileSync(path.join(__dirname, "strings-allowed.txt"), "utf8").split(/\r?\n/).filter((l) => l && !l.startsWith("#")));
const code = (s) =>
  !/[A-Za-z]{2,}/.test(s) ||
  /^[a-z0-9_.\-\/\\:*?#%=]+$/.test(s) ||
  /^[A-Z0-9_]+(=.*)?$/.test(s) ||
  /^[#.\[]/.test(s) ||
  /^[a-z]+[A-Z][A-Za-z0-9]*$/.test(s) ||
  /^\s*([a-z-]+\s*:\s*[^;A-Z]+;?\s*)+$/.test(s) && !/[A-Z]/.test(s) ||
  /^(https?:|[A-Z]:\\)/.test(s) ||
  /^(b|muted|small|primary|danger|more|ok|bad|warn|on|row|spacer|badge|panel|check|q|ql|qrow|qcol|f|log|err|run|card|add|light|toast|modal|split|list|src|override|profile|fps)( [a-z]+)*$/.test(s) ||
  allowed.has(s);

const problems = [];
const usedKeys = new Set();
for (const f of fs.readdirSync(path.join(root, "src")).filter((f) => f.endsWith(".ts") && f !== "i18n.ts").map((f) => `src/${f}`)) {
  const text = fs.readFileSync(path.join(root, f), "utf8");
  const sf = ts.createSourceFile(f, text, ts.ScriptTarget.Latest, true, ts.ScriptKind.TS);
  const visit = (n) => {
    if (ts.isCallExpression(n) && n.expression.getText(sf) === "tr") {
      const a = n.arguments[0];
      if (a && ts.isStringLiteral(a)) usedKeys.add(a.text);
      n.arguments.slice(1).forEach(visit);
      return;
    }
    if (ts.isImportDeclaration(n) || ts.isLiteralTypeNode(n) || ts.isCaseClause(n) && false) return;
    let s = null;
    if (ts.isStringLiteral(n) || ts.isNoSubstitutionTemplateLiteral(n)) s = n.text;
    else if (ts.isTemplateExpression(n)) s = [n.head.text, ...n.templateSpans.map((x) => x.literal.text)].join(" ").trim();
    if (s !== null) {
      const p = n.parent;
      const skip =
        ts.isPropertyAssignment(p) && p.name === n ||
        ts.isPropertyAssignment(p) && /^["']?(class|style|id|type|for|name|accept|href|role)["']?$/.test(p.name.getText(sf)) ||
        ts.isElementAccessExpression(p) ||
        ts.isBinaryExpression(p) && /^(===|!==|==|!=|in)$/.test(p.operatorToken.getText(sf)) ||
        ts.isCaseClause(p) ||
        ts.isCallExpression(p) && /^(api\.|invoke|listen|h$|document\.|.*\.(includes|startsWith|endsWith|split|join|replace|test|match|getElementById|querySelector|toggle|locator)$)/.test(p.expression.getText(sf)) && !(p.expression.getText(sf) === "h" && p.arguments[0] !== n);
      // A literal child of h(tag, attrs, ...) is always shown, even a single word.
      const shownChild = ts.isCallExpression(p) && p.expression.getText(sf) === "h" && p.arguments.indexOf(n) >= 2 && /[A-Za-z]/.test(s);
      if (!skip && (shownChild || !code(s.trim()))) {
        const { line } = sf.getLineAndCharacterOfPosition(n.getStart(sf));
        problems.push(`${f}:${line + 1}: ${JSON.stringify(s)}`);
      }
      if (ts.isTemplateExpression(n)) n.templateSpans.forEach((x) => visit(x.expression));
      return;
    }
    ts.forEachChild(n, visit);
  };
  visit(sf);
}
// Back end: literals with words in them outside test modules, log lines and tr!(...) are reported
// the same way (format!/bail!/anyhow! text included).
const rsCode = (s) => code(s) || /\.(json|ini|dll|exe|log|zip|txt|addon64|addon|cmd|ps1)$/i.test(s) || !/\s/.test(s.trim()) || allowedRx.some((r) => r.test(s));
const allowedRx = [...allowed].filter((a) => a.startsWith("/") && a.endsWith("/")).map((a) => new RegExp(a.slice(1, -1)));
function rustLiterals(text) {
  const out = [];
  const tests = [...text.matchAll(/#\[cfg\(test\)\]\s*(?:pub(?:\(crate\))?\s+)?mod\s+\w+\s*\{/g)].map((m) => {
    let i = m.index + m[0].length, depth = 1;
    while (depth && i < text.length) {
      if (text[i] === '"') { i++; while (i < text.length && text[i] !== '"') i += text[i] === "\\" ? 2 : 1; }
      else if (text[i] === "{") depth++;
      else if (text[i] === "}") depth--;
      i++;
    }
    return [m.index, i];
  });
  let i = 0;
  while (i < text.length) {
    if (text.startsWith("//", i)) { const e = text.indexOf("\n", i); i = e < 0 ? text.length : e; continue; }
    const ch = /'(\\.|[^\\'])'/y; ch.lastIndex = i;
    if (text[i] === "'" && ch.test(text)) { i = ch.lastIndex; continue; }
    const raw = /r(#*)"/y; raw.lastIndex = i;
    const rm = raw.exec(text);
    let start = -1, end = -1, val = "";
    if (rm && !/\w/.test(text[i - 1] ?? "")) {
      const close = '"' + rm[1];
      start = i; const b = i + rm[0].length; const c = text.indexOf(close, b);
      end = c < 0 ? text.length : c + close.length; val = text.slice(b, c < 0 ? text.length : c);
    } else if (text[i] === '"') {
      start = i; let j = i + 1; while (j < text.length && text[j] !== '"') j += text[j] === "\\" ? 2 : 1; end = j + 1; val = text.slice(i + 1, j);
    }
    if (start < 0) { i++; continue; }
    const inTest = tests.some(([a, b]) => start >= a && start < b);
    let before = text.slice(Math.max(0, start - 160), start);
    if (before.includes(";")) before = before.slice(before.lastIndexOf(";") + 1);
    const skip = inTest || /(\btr!\(|include_str!\(|#\[|\bserde\b)\s*$/.test(before) ||
      /(\blog\(|\.log\(|\bexpect\(|unreachable!\(|strip_prefix\(|rsplit\(|Regex::new\(|assert(_eq|_ne)?!\(|\.contains\(|\.ends_with\(|\.starts_with\()/.test(before) || /(==|!=|=>)\s*$/.test(before) || /^\s*(=>|==|!=)/.test(text.slice(end, end + 4));
    if (!skip) out.push([start, val]);
    i = end;
  }
  return out;
}
for (const f of fs.readdirSync(path.join(root, "src-tauri", "src")).filter((f) => f.endsWith(".rs") && !["i18n.rs", "starts.rs"].includes(f))) {
  const text = fs.readFileSync(path.join(root, "src-tauri", "src", f), "utf8");
  for (const [at, v] of rustLiterals(text)) {
    const plain = v.replace(/\{[^{}]*\}/g, "x").replace(/\\(.)/g, (_, c) => ("nrt".includes(c) ? " " : c));
    if (!allowed.has(v) && !rsCode(plain.trim()) && /[A-Za-z]{2,}/.test(plain)) problems.push(`src-tauri/src/${f}:${text.slice(0, at).split("\n").length}: ${JSON.stringify(v)}`);
  }
}
// Back-end keys: tr!("key" and i18n::t("key".
for (const f of fs.readdirSync(path.join(root, "src-tauri", "src")).filter((f) => f !== "i18n.rs")) {
  const text = fs.readFileSync(path.join(root, "src-tauri", "src", f), "utf8");
  for (const m of text.matchAll(/(?:\btr!\(|\bi18n::t\()\s*"([^"]+)"/g)) usedKeys.add(m[1]);
}
// Keys built at run time ("ui.check.<id>" and the like) are listed with a trailing * in the allowed file.
const prefixes = [...allowed].filter((a) => a.endsWith("*")).map((a) => a.slice(0, -1));
for (const k of usedKeys) if (!(k in en)) problems.push(`missing in en.json: ${k}`);
for (const k of Object.keys(en)) if (!usedKeys.has(k) && !prefixes.some((p) => k.startsWith(p))) problems.push(`unused in en.json: ${k}`);
if (problems.length) {
  console.log(problems.join("\n"));
  console.log(`${problems.length} found`);
  process.exit(1);
}
console.log(`ok: ${usedKeys.size} keys, no text outside the locale file`);
