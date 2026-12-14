// Fails when Vice Deck's own source could reach the network. Downloads are left to the scripts in
// release-scripts\, which Vice Deck only starts (after showing the command) and never reads from
// the network itself. Run by `pnpm build` and `npm run check:network`.
const fs = require("fs");
const path = require("path");

const root = path.join(__dirname, "..");
const found = [];

// Calls and types that open connections, in TypeScript and Rust.
const code = [
  /\bfetch\s*\(/, /\bXMLHttpRequest\b/, /\bWebSocket\b/, /\bEventSource\b/, /\bsendBeacon\b/,
  /\bWebTransport\b/, /\bRTCPeerConnection\b/, /navigator\.serviceWorker/, /\bimportScripts\b/,
  /\bstd::net\b/, /\bTcpStream\b/, /\bTcpListener\b/, /\bUdpSocket\b/, /\bToSocketAddrs\b/,
  /\breqwest\b/, /\bureq\b/, /\bhyper\b/, /\bisahc\b/, /\bcurl\b/, /\btungstenite\b/,
  /\bWin32_Networking\b/, /\bWinHttp\w*/, /\bInternetOpen\w*/, /\bURLDownloadToFile\w*/,
  /\bInvoke-WebRequest\b/, /\bInvoke-RestMethod\b/, /\bStart-BitsTransfer\b/, /Net\.WebClient/,
  /\bplugin-http\b/, /\bplugin_http\b/, /\bplugin-updater\b/, /\bplugin_updater\b/,
  /\bplugin-websocket\b/, /\bplugin-upload\b/,
];
// Crates and packages that are network clients.
const deps = /^(reqwest|ureq|hyper|hyper-util|isahc|curl|attohttpc|surf|tungstenite|tokio-tungstenite|tauri-plugin-(http|updater|websocket|upload)|@tauri-apps\/plugin-(http|updater|websocket|upload)|axios|node-fetch|got|ws)$/;

function walk(dir, exts, out = []) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) walk(p, exts, out);
    else if (exts.includes(path.extname(e.name))) out.push(p);
  }
  return out;
}

const files = [
  ...walk(path.join(root, "src"), [".ts", ".js", ".html", ".css"]),
  ...walk(path.join(root, "src-tauri", "src"), [".rs"]),
  path.join(root, "index.html"),
];
for (const f of files) {
  const lines = fs.readFileSync(f, "utf8").split(/\r?\n/);
  lines.forEach((l, i) => {
    // Comments may name things (this check itself, the scripts); code may not.
    const text = l.replace(/^\s*(\/\/\/?|\/\/!|\*|\/\*).*$/, "").replace(/\s\/\/.*$/, "");
    for (const r of code) if (r.test(text)) found.push(`${path.relative(root, f)}:${i + 1}: ${l.trim()}`);
  });
}

// Direct dependencies.
const cargo = fs.readFileSync(path.join(root, "src-tauri", "Cargo.toml"), "utf8");
let inDeps = false;
for (const l of cargo.split(/\r?\n/)) {
  if (/^\[/.test(l)) inDeps = /dependencies\]$/.test(l.trim());
  else if (inDeps) {
    const m = /^([A-Za-z0-9_-]+)\s*=/.exec(l);
    if (m && deps.test(m[1])) found.push(`src-tauri/Cargo.toml: ${l.trim()}`);
    if (/Win32_Networking/.test(l)) found.push(`src-tauri/Cargo.toml: ${l.trim()}`);
  }
}
const pkg = JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8"));
for (const k of Object.keys(pkg.dependencies ?? {})) if (deps.test(k)) found.push(`package.json: ${k}`);

// What the window may do: no http, updater, websocket or upload permission.
const caps = path.join(root, "src-tauri", "capabilities");
for (const f of fs.existsSync(caps) ? fs.readdirSync(caps) : []) {
  const t = fs.readFileSync(path.join(caps, f), "utf8");
  for (const m of t.matchAll(/"(http|updater|websocket|upload):[^"]*"/g)) found.push(`src-tauri/capabilities/${f}: ${m[0]}`);
}

if (found.length) {
  console.error(found.join("\n"));
  console.error(`${found.length} found: Vice Deck's own code must not reach the network (downloads belong in release-scripts).`);
  process.exit(1);
}
console.log(`ok: no network code in ${files.length} source files or the dependencies`);
