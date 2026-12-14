import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open as pick, save as pickSave } from "@tauri-apps/plugin-dialog";
import { api, AppView, Check, CheckInfo, Detected, Install, InstallFiles, KeyInfo, LaunchOption, ModFile, Player, PlayerCard, Preset, Profile, Progress, ReshadeProfile, RunEnded, Schema, SyncStatus } from "./api";

type View = "players" | "settings" | "installs" | "paths" | "tools" | "trouble" | "running";
let view: View = "players";
let S: AppView;
let lastRun: RunEnded | null = null;
let progress: Progress | null = null;
const logLines: string[] = [];
let settingsTarget: { kind: "profile"; id: string } | { kind: "player"; id: string } | { kind: "reshade"; id: string } | null = null;
let settingsInstall = "";
let settingsSearch = "";
let editingInstall: Install | null = null;
/** Minimized while playing: nothing is shown or counted until the game exits. */
let idle = false;
/** The game exited and the launcher is reading its log (after an idle run). */
let readingLog = false;
/** The game's live log (Running tab: its lines, progress, FPS); off = nothing reads them until it exits. */
let liveOn = true;
/** Turned off with the switch while the window was up: restoring or focusing it doesn't turn it on again. */
let liveOffByHand = false;
let idleSince = 0;
let checkInfos: CheckInfo[] = [];
const checkResults: Record<string, Check> = {};
let filesResult: InstallFiles | null = null;

// ---------- tiny DOM helper ----------
type Attrs = Record<string, unknown>;
type Kid = Node | string | null | undefined | false;
function h(tag: string, attrs: Attrs = {}, ...kids: Kid[]): HTMLElement {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v === undefined || v === null || v === false) continue;
    if (k.startsWith("on")) el.addEventListener(k.slice(2), v as EventListener);
    else if (k === "class") el.className = String(v);
    else if (k === "value") (el as HTMLInputElement).value = String(v);
    else if (k === "checked") (el as HTMLInputElement).checked = Boolean(v);
    else if (k === "selected") (el as HTMLOptionElement).selected = Boolean(v);
    else el.setAttribute(k, v === true ? "" : String(v));
  }
  for (const c of kids) if (c !== null && c !== undefined && c !== false) el.append(c);
  return el;
}
const btn = (label: string, onclick: () => unknown, cls = "b", extra: Attrs = {}) =>
  h("button", { class: cls, onclick: () => void run(onclick), ...extra }, label);
const field = (label: string, input: HTMLElement, after?: HTMLElement) =>
  h("label", { class: "f" }, h("span", {}, label), input, after ?? h("span"));
const pct = (p: number | null | undefined) => (p === null || p === undefined ? "?" : `${p.toFixed(1)} %`);
const mins = (s: number) => (s >= 3600 ? `${Math.floor(s / 3600)} h ${Math.floor((s % 3600) / 60)} min` : `${Math.floor(s / 60)} min ${s % 60} s`);

function toast(text: string, err = false) {
  document.querySelector(".toast")?.remove();
  const t = h("div", { class: `toast${err ? " err" : ""}`, onclick: () => t.remove() }, text);
  document.body.append(t);
  if (!err) setTimeout(() => t.remove(), 6000);
}

async function run(f: () => unknown) {
  try {
    const r = await f();
    if (typeof r === "string" && r) toast(r);
  } catch (e) {
    toast(String(e), true);
  }
}

/** Yes/no in the launcher's own style; stacks above an open dialog without closing it. */
function ask(text: string, yes = "OK"): Promise<boolean> {
  return new Promise((resolve) => {
    const done = (v: boolean) => { bg.remove(); resolve(v); };
    const ok = btn(yes, () => done(true), "b primary");
    const bg = h("div", { class: "modal-bg ask", onclick: (e: Event) => { if (e.target === bg) done(false); } },
      h("div", { class: "modal small-modal", onkeydown: (e: KeyboardEvent) => { if (e.key === "Escape") { e.stopPropagation(); done(false); } } },
        h("p", {}, text), h("div", { class: "row" }, h("span", { class: "spacer" }), btn("Cancel", () => done(false)), ok)));
    document.body.append(bg);
    ok.focus();
  });
}

/** True while a native file dialog is open: its closing refocuses the window, which must not re-render a form. */
let picking = false;
async function pickFolder(current?: string) {
  picking = true;
  try {
    const r = await pick({ directory: true, defaultPath: current || undefined });
    return typeof r === "string" ? r : null;
  } finally {
    setTimeout(() => (picking = false), 500);
  }
}
async function pickFile(current?: string, ext?: string[]) {
  picking = true;
  try {
    const r = await pick({ directory: false, defaultPath: current || undefined, filters: ext ? [{ name: ext.join(", "), extensions: ext }] : undefined });
    return typeof r === "string" ? r : null;
  } finally {
    setTimeout(() => (picking = false), 500);
  }
}
async function pickFiles(ext?: string[]) {
  picking = true;
  try {
    const r = await pick({ directory: false, multiple: true, filters: ext ? [{ name: ext.join(", "), extensions: ext }] : undefined });
    return Array.isArray(r) ? r : typeof r === "string" ? [r] : [];
  } finally {
    setTimeout(() => (picking = false), 500);
  }
}
function pathInput(value: string, onchange: (v: string) => void, file = false, ext?: string[]): [HTMLElement, HTMLElement] {
  const i = h("input", { value, onchange: () => onchange(i.value) }) as HTMLInputElement;
  const b = btn("…", async () => {
    const p = file ? await pickFile(i.value, ext) : await pickFolder(i.value);
    if (p) {
      i.value = p;
      onchange(p);
    }
  });
  return [i, b];
}

function modal(...kids: Kid[]) {
  closeModal();
  const bg = h("div", { class: "modal-bg", onclick: (e: Event) => { if (e.target === bg) closeModal(); } }, h("div", { class: "modal" }, ...kids));
  document.body.append(bg);
}
function closeModal() {
  document.querySelector(".modal-bg:not(.ask)")?.remove();
}

// ---------- render ----------
async function refresh() {
  S = await api.state();
  document.documentElement.classList.toggle("light", S.config.theme === "light");
  render();
}

let restoreScroll: number | null = null;
function render() {
  const app = document.getElementById("app")!;
  const prev = document.querySelector("main");
  const keep = prev && prev.dataset.view === view ? prev.scrollTop : 0;
  const navItem = (v: View, label: string) => h("button", { class: view === v ? "on" : "", onclick: () => { view = v; void run(refresh); } }, label);
  const nav = h("nav", {},
    h("h1", {}, "Playthrough Launcher"), S.version ? h("div", { class: "muted small", id: "version", style: "margin:-6px 0 8px" }, `v${S.version}`) : null,
    navItem("players", "Play"), navItem("settings", "Settings"), navItem("installs", "Installs"),
    navItem("paths", "Options & paths"), navItem("tools", "Tools"), navItem("trouble", "Troubleshooting"),
    S.running || lastRun ? h("button", { class: `run ${view === "running" ? "on" : ""}`, onclick: () => { view = "running"; render(); } }, S.running ? `● Running: ${S.running.mode}` : "Last run") : null,
  );
  const main = h("main", { "data-view": view });
  const views: Record<View, (m: HTMLElement) => void> = { players: viewPlayers, settings: viewSettings, installs: viewInstalls, paths: viewPaths, tools: viewTools, trouble: viewTrouble, running: viewRunning };
  views[view](main);
  app.replaceChildren(nav, main);
  main.scrollTop = keep;
  restoreScroll = keep;
}

const current = () => S.players.find((p) => p.player.id === S.config.currentPlayer) ?? null;
const installOf = (p: Player | undefined | null) => S.config.installs.find((i) => i.id === (p?.install || S.config.defaultInstall)) ?? null;
const startRun = async (f: () => Promise<unknown>) => {
  await f();
  logLines.length = 0;
  lastRun = null;
  progress = null;
  idle = false;
  readingLog = false;
  liveOn = true;
  liveOffByHand = false;
  view = "running";
  await refresh();
};

async function setLive(on: boolean, byHand = false) {
  liveOffByHand = byHand && !on;
  liveOn = on;
  await api.setLiveLog(on);
  if (view === "running") render();
}

/** A game started minimized: restoring the window turns the live log on, minimizing it again turns it off. */
async function followWindow() {
  if (!S?.running || !idle || Date.now() - idleSince < 3000) return;
  let min: boolean;
  try { min = await getCurrentWindow().isMinimized(); } catch { return; }
  if (min && liveOn) { liveOffByHand = false; await setLive(false); }
  else if (!min && !liveOn && !liveOffByHand) await setLive(true);
}
try {
  const w = getCurrentWindow();
  void w.onResized(() => void followWindow()).catch(() => undefined);
  void w.onFocusChanged(() => void followWindow()).catch(() => undefined);
} catch { /* no window API (UI tests) */ }
document.addEventListener("visibilitychange", () => void followWindow());

function viewPlayers(m: HTMLElement) {
  const cur = current();
  m.append(h("div", { class: "row" }, h("h2", {}, "Play"), h("span", { class: "spacer" }),
    S.config.installs.length ? h("span", { class: "muted" }, "Default install") : null,
    S.config.installs.length
      ? h("select", { onchange: (e: Event) => run(async () => { await api.setDefaultInstall((e.target as HTMLSelectElement).value); await refresh(); }) },
        ...S.config.installs.map((i) => h("option", { value: i.id, selected: i.id === S.config.defaultInstall }, i.name)))
      : btn("Add an install", () => { view = "installs"; editingInstall = blankInstall(); render(); })));
  const cards = h("div", { class: "cards" });
  for (const c of S.players) {
    const p = c.player;
    cards.append(h("div", { class: `card ${p.id === S.config.currentPlayer ? "on" : ""}`, onclick: () => run(async () => { await api.selectPlayer(p.id); await refresh(); }) },
      h("div", { class: "name" }, h("span", { class: "dot", style: `background:${p.color}` }), p.name, p.locked ? h("span", { class: "badge" }, "locked") : null),
      c.sync ? h("div", { class: `sync s-${c.sync.state}`, title: c.sync.detail }, syncLabel(c.sync)) : null,
      h("div", { class: "meta" }, c.saves ? `${pct(c.percent)} · ${c.chapter ?? ""}` : "No saves yet", h("br"), c.mission ?? "", h("br"), p.lastPlayed ? `Played ${p.lastPlayed.replace("T", " ").slice(0, 16)}` : ""),
      h("div", { class: "icons", onclick: (e: Event) => e.stopPropagation() },
        btn("Saves", () => openArchive(p.id), "b", { title: "Live slots, every archived save, and backups" }),
        btn("Settings", () => { settingsTarget = { kind: "player", id: p.id }; view = "settings"; render(); }, "b", { title: "This player's settings overrides" }),
        btn("⋯", () => editPlayer(p), "b more", { title: "Edit player" }))));
  }
  cards.append(h("div", { class: "card add", title: "New player", onclick: () => newPlayer() }, "+"));
  const steps = gettingStarted();
  if (steps) m.append(steps);
  m.append(cards);
  if (!cur) {
    m.append(h("p", { class: "muted" }, S.players.length ? "Pick a player." : "Make a player with +, then import saves under Options & paths."));
    return;
  }
  const p = cur.player;
  const inst = installOf(p);
  const overrides = Object.keys(p.overrides).length;
  const warn: string[] = [];
  if (!S.config.installs.length) warn.push("No install yet: add one under Installs.");
  if (!S.gameExeFound) warn.push("Game folder not set or game exe missing: see Paths & import.");
  if (S.runningLayers.length && !S.running) warn.push(`${S.runningLayers.join(", ")} is running outside the launcher.`);
  m.append(playPanel(cur, inst, warn, overrides));
}

const LARP_FOLDER_ABOUT = "After each session, copy this player's saves into larp's own folder (%LOCALAPPDATA%\\larp\\data), so larp started on its own continues this playthrough. What was there moves to %LOCALAPPDATA%\\larp\\_to_delete first, and saves made there outside the launcher are archived into this player before the next Play.";

/** Folds (<details>) that are open, by name: a fold stays open across the re-render that a change
 * made inside it causes. Every fold goes through fold(). */
const openFolds = new Set<string>();
function fold(name: string, attrs: Attrs, summary: string, ...body: Kid[]) {
  return h("details", { ...attrs, "data-fold": name, open: openFolds.has(name), ontoggle: (e: Event) => { if ((e.target as HTMLDetailsElement).open) openFolds.add(name); else openFolds.delete(name); } },
    h("summary", {}, summary), ...body);
}

/** The current player's Play panel: the choices that matter before a run, each saved as it's
 *  changed, then the buttons. Everything here is also in the player's ⋯ dialog. */
function playPanel(cur: PlayerCard, inst: Install | null, warn: string[], overrides: number): HTMLElement {
  const p = cur.player;
  const kind = inst ? S.kindDefs?.[inst.kind] : undefined;
  const iv = S.installs.find((x) => x.install.id === inst?.id);
  const save = async (change: Partial<Player>) => { await api.updatePlayer({ ...p, ...change }); await refresh(); };
  const setOpt = (key: string, val: string) => {
    const o = { ...p.options };
    if (val) o[key] = val; else delete o[key];
    return save({ options: o });
  };
  const sel = (id: string, value: string, choices: [string, string][], onchange: (v: string) => unknown, title = "") =>
    h("select", { id, title, onchange: (e: Event) => run(() => onchange((e.target as HTMLSelectElement).value)) },
      ...choices.map(([v, l]) => h("option", { value: v, selected: v === value }, l)));
  const quick = (label: string, control: HTMLElement, note?: Kid) => h("label", { class: "q" }, h("span", { class: "ql" }, label), control, note ? h("span", { class: "muted small" }, note) : null);
  const defInst = S.config.installs.find((i) => i.id === S.config.defaultInstall);
  const prof = S.profiles.find((x) => x.id === (p.profile || S.config.defaultProfile));
  const brings = profileBrings(prof);
  const consoleName: Record<string, string> = { "series-x": "Series X", "series-s": "Series S" };
  const items: HTMLElement[] = [
    quick("Install", sel("q-install", p.install, [["", `Default (${defInst?.name ?? "none"})`], ...S.config.installs.map((i) => [i.id, i.name] as [string, string])], (v) => save({ install: v }))),
    quick("Profile", sel("q-profile", p.profile, [["", `Default (${S.profiles.find((x) => x.id === S.config.defaultProfile)?.name ?? "none"})`], ...S.profiles.map((x) => [x.id, x.name] as [string, string])], (v) => save({ profile: v })),
      [brings, `${overrides} setting override${overrides === 1 ? "" : "s"}`].filter(Boolean).join(" · ")),
    quick("Console", sel("q-console", p.console, [["", prof?.options?.console ? `Profile's (${consoleName[prof.options.console] ?? prof.options.console})` : `The install's (${consoleName[inst?.console ?? ""] ?? "layer default"})`], ["series-x", "Series X"], ["series-s", "Series S"]], (v) => save({ console: v }))),
  ];
  if (kind?.mods) {
    items.push(quick("Mods", h("span", { class: "qrow" },
      sel("q-mods", p.mods, [["", "Install's mods folder"], ...(kind.mods.dirEnv ? [["player", "Own folder, then the install's"] as [string, string]] : []), ["off", "None"]], (v) => save({ mods: v })),
      btn("Manage…", () => modsDialog(p.id), "b small"))));
  }
  const opts = kind?.launchOptions ?? [];
  const dlss = opts.find((o) => o.key === "dlss5");
  if (dlss && inst) {
    const ready = iv?.dlss5 === "ready";
    const own = pickOf(p.options.reshade, p.options.dlss5);
    const fromProf = profilePick(prof) || "off";
    const eff = own || fromProf;
    const on = eff !== "off";
    const setPick = (v: string) => {
      const o = { ...p.options };
      delete o.dlss5;
      if (v) o.reshade = v; else delete o.reshade;
      return save({ options: o });
    };
    const rsId = on && eff !== "install" ? eff : "";
    items.push(quick("DLSS 5 / ReShade", h("span", { class: "qrow" },
      sel("q-reshade", own, [["", `Profile's (${pickLabel(fromProf)})`], ...pickChoices()], setPick, dlss.about),
      btn(ready ? "Files…" : "Set up…", () => dlss5Dialog(p.id), "b small"),
      rsId ? btn("Edit…", () => { settingsTarget = { kind: "reshade", id: rsId }; view = "settings"; render(); }, "b small") : null),
      ready ? (on ? "off by default; this player's or profile's choice wins" : "") : h("span", { class: on ? "bad" : "muted small" },
        `DLSS 5 ${iv?.dlss5 === "incomplete" ? "files incomplete" : "not set up"}${on ? ": Play will refuse until it is" : ""}`)));
  }
  items.push(quick("larp's own save folder", h("label", { class: "check", id: "q-larp" },
    h("input", { type: "checkbox", checked: !!p.syncLarpFolder, onchange: (e: Event) => run(() => save({ syncLarpFolder: (e.target as HTMLInputElement).checked })) }),
    h("span", {}, "Keep in step with this player")), h("span", { title: LARP_FOLDER_ABOUT }, "after each session; the old copy goes to _to_delete")));
  if (S.config.syncFolder && !p.syncId) {
    items.push(quick("Sync between PCs", h("span", { class: "qrow" },
      btn("Share to the sync folder", () => shareFlow(p), "b small primary", { id: "q-share" })),
      h("span", { class: "bad" }, "not shared yet: nothing of this player is in the sync folder")));
  } else if (!S.config.syncFolder) {
    items.push(quick("Sync between PCs", h("span", { class: "muted small" }, "off"), h("span", {}, "set a sync folder under Options & paths")));
  }
  const rest = opts.filter((o) => o.key !== "dlss5");
  const above = (k: string) => prof?.options?.[k] ? ["Profile's", prof.options[k]] as const : ["Install's", inst?.options?.[k]] as const;
  const changed = rest.filter((o) => p.options[o.key]).length;
  const launcherOpt = (key: "showFps" | "minimizeWhilePlaying", on: boolean) => run(async () => {
    await api.saveLauncherOptions({ showFps: S.config.showFps ?? true, minimizeWhilePlaying: S.config.minimizeWhilePlaying ?? false, checksBeforePlay: { ...(S.config.checksBeforePlay ?? {}) }, [key]: on });
    await refresh();
  });
  items.push(quick("While playing", h("span", { class: "qcol" },
    h("label", { class: "check" }, h("input", { type: "checkbox", id: "q-fps", checked: S.config.showFps ?? true, onchange: (e: Event) => launcherOpt("showFps", (e.target as HTMLInputElement).checked) }), h("span", {}, "Show FPS and frame time")),
    h("label", { class: "check" }, h("input", { type: "checkbox", id: "q-minimize", checked: S.config.minimizeWhilePlaying ?? false, onchange: (e: Event) => launcherOpt("minimizeWhilePlaying", (e.target as HTMLInputElement).checked) }), h("span", {}, "Minimize the launcher"))),
    h("span", {}, "for every player; also under Options & paths")));
  const more = rest.length ? fold("play-launch-options", { class: "more-opts", id: "q-more" },
    `Launch options${changed ? ` (${changed} set for ${p.name})` : ""}`,
    h("div", { class: "quick" }, ...rest.map((o) => quick(o.label,
      sel(`q-opt-${o.key}`, p.options[o.key] ?? "", [["", `${above(o.key)[0]} (${choiceLabel(o, above(o.key)[1]) ?? "layer default"})`], ...o.choices.map((c) => [c.value, c.label] as [string, string])], (v) => setOpt(o.key, v), o.about))))) : null;
  return h("div", { class: "panel play" },
    h("div", { class: "row" },
      h("h3", { style: "margin:0" }, `${p.name}`),
      h("span", { class: "muted small" }, inst ? `${inst.name} · data ${cur.dataDir}` : ""),
      h("span", { class: "spacer" }),
      btn("Back up now", async () => { const r = await api.backupNow(p.id); await refresh(); return r; }, "b", { disabled: !!S.running }),
      btn("Preload", () => startRun(() => api.tool("preload", p.id)), "b", { disabled: !!S.running || !inst }),
      btn(`▶ Play as ${p.name}`, () => playFlow(cur), "b primary", { disabled: !!S.running || !inst })),
    warn.length ? h("div", { class: "warn", style: "margin:10px 0" }, ...warn.map((w) => h("div", {}, `⚠ ${w}`))) : null,
    h("div", { class: "quick" }, ...items),
    more,
    cur.sync ? syncPanel(cur) : null,
    p.lastSummary ? h("p", { class: "small" }, `Last run: ${p.lastSummary}`) : null);
}

/** The first steps, shown on Play until each is done. */
function gettingStarted(): HTMLElement | null {
  const go = (v: View) => () => { view = v; render(); };
  const steps: [boolean, string, string, () => unknown][] = [
    [S.gameExeFound, "Choose the game folder", "Options & paths", go("paths")],
    [S.config.installs.length > 0, "Add a layer install (VODKA or larp)", "Installs", go("installs")],
    [S.players.length > 0, "Make a player for your playthrough", "New player", () => newPlayer()],
    [S.players.some((c) => c.saves > 0), "Bring in saves you already have (optional)", "Options & paths", go("paths")],
  ];
  if (steps.slice(0, 3).every(([done]) => done)) return null;
  return h("div", { class: "panel getting-started", id: "getting-started" },
    h("h3", { style: "margin:0 0 6px" }, "Getting started"),
    h("p", { class: "muted small" }, "Then select the player and press Play. After a driver update, press Preload once per install first."),
    ...steps.map(([done, label, button, act], i) => h("div", { class: `row step ${done ? "done" : ""}` },
      h("span", { class: "n" }, done ? "✓" : String(i + 1)), h("span", {}, label), h("span", { class: "spacer" }),
      done ? null : btn(button, act, i === steps.findIndex(([d]) => !d) ? "b primary" : "b"))));
}

function newPlayer() {
  const create = async () => { const p = await api.createPlayer(i.value); await api.selectPlayer(p.id); closeModal(); await refresh(); };
  const i = h("input", { placeholder: "Name", onkeydown: (e: KeyboardEvent) => { if (e.key === "Enter") void run(create); if (e.key === "Escape") closeModal(); } }) as HTMLInputElement;
  modal(h("h2", {}, "New player"), field("Name", i),
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn("Cancel", closeModal), btn("Create", create, "b primary")));
  i.focus();
}

/** One select per launch option of a kind. `values` is changed in place; "" removes the key. */
function optionFields(kind: string, values: Record<string, string>, defaultLabel: (o: LaunchOption) => string): HTMLElement[] {
  const k = S.kindDefs?.[kind];
  if (!k?.launchOptions?.length) return [];
  // DLSS 5 is chosen with its ReShade setup on the Play panel and in settings profiles.
  return k.launchOptions.filter((o) => o.key !== "dlss5").map((o) => {
    const sel = h("select", { "data-option": o.key, title: o.about, onchange: () => { if (sel.value) values[o.key] = sel.value; else delete values[o.key]; } },
      h("option", { value: "" }, defaultLabel(o)),
      ...o.choices.map((c) => h("option", { value: c.value, selected: values[o.key] === c.value }, c.label))) as HTMLSelectElement;
    return field(o.label, sel, h("span", { class: "muted small" }, o.about));
  });
}
const choiceLabel = (o: LaunchOption, v: string | undefined) => o.choices.find((c) => c.value === v)?.label;

function editPlayer(p: Player) {
  const d = { ...p, options: { ...(p.options ?? {}) }, mods: p.mods ?? "" };
  const pInst = S.config.installs.find((i) => i.id === (d.install || S.config.defaultInstall));
  const kindDef = pInst ? S.kindDefs?.[pInst.kind] : undefined;
  const name = h("input", { value: d.name, oninput: (e: Event) => (d.name = (e.target as HTMLInputElement).value) });
  const color = h("input", { type: "color", value: d.color, oninput: (e: Event) => (d.color = (e.target as HTMLInputElement).value) });
  const install = h("select", { onchange: (e: Event) => (d.install = (e.target as HTMLSelectElement).value) },
    h("option", { value: "" }, "Default install"), ...S.config.installs.map((i) => h("option", { value: i.id, selected: i.id === d.install }, i.name)));
  const consoleSel = h("select", { onchange: (e: Event) => (d.console = (e.target as HTMLSelectElement).value) },
    ...[["", "The install's"], ["series-x", "Series X"], ["series-s", "Series S"]].map(([v, l]) => h("option", { value: v, selected: v === d.console }, l)));
  const locked = h("input", { type: "checkbox", checked: d.locked, onchange: (e: Event) => (d.locked = (e.target as HTMLInputElement).checked) });
  const toSm = h("input", { type: "checkbox", checked: d.copyToSaveManager, onchange: (e: Event) => (d.copyToSaveManager = (e.target as HTMLInputElement).checked) });
  const toLarp = h("input", { type: "checkbox", checked: d.syncLarpFolder, onchange: (e: Event) => (d.syncLarpFolder = (e.target as HTMLInputElement).checked) });
  const confirmBox = h("input", { placeholder: "Type the name to delete", style: "flex:1;min-width:220px" }) as HTMLInputElement;
  const modsSel = h("select", { onchange: (e: Event) => (d.mods = (e.target as HTMLSelectElement).value) },
    ...[["", "The install's mods folder"], ...(kindDef?.mods?.dirEnv ? [["player", "This player's own folder, then the install's"]] : []), ["off", "None (no mods)"]]
      .map(([v, l]) => h("option", { value: v, selected: v === d.mods }, l)));
  const opts = pInst ? optionFields(pInst.kind, d.options, (o) => `The install's (${choiceLabel(o, pInst.options?.[o.key]) ?? "layer default"})`) : [];
  modal(h("h2", {}, `Player: ${p.name}`), field("Name", name), field("Colour", color), field("Install", install), field("Console", consoleSel), field("Locked", h("span", { class: "check" }, locked, h("span", { class: "muted small" }, "restores need the player's name typed"))),
    field("Save manager", h("span", { class: "check" }, toSm, h("span", { class: "muted small" },
      S.config.saveManagerDir ? `also copy this player's saves into ${S.config.saveManagerDir}\\library` : "set the save-manager folder under Paths first"))),
    field("larp's own folder", h("span", { class: "check" }, toLarp, h("span", { class: "muted small" }, LARP_FOLDER_ABOUT))),
    opts.length ? h("h3", {}, "Launch options") : null,
    opts.length ? h("p", { class: "muted small" }, `Each starts at the install's choice (${pInst!.name}). Change the install first if you change the Install above.`) : null,
    ...opts,
    kindDef?.mods ? field("Mods", modsSel, btn("Manage…", () => modsDialog(p.id))) : null,
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn("Cancel", closeModal), btn("Save", async () => { const r = await api.updatePlayer(d); closeModal(); await refresh(); return r || undefined; }, "b primary")),
    ...syncSection(p),
    h("h3", {}, "Delete"), h("p", { class: "muted small" }, "Moves the player's folder (saves, library, backups) to _to_delete. Nothing is erased."),
    h("div", { class: "row" }, confirmBox, btn("Delete player", async () => { const r = await api.deletePlayer(p.id, confirmBox.value); closeModal(); await refresh(); return `Moved to ${r}`; }, "b danger")));
}

// ---------- sync ----------
const SYNC_LABEL: Record<string, string> = {
  inSync: "✓ In sync", ahead: "↑ Saves to send", newer: "↓ Newer saves", pushPending: "↑ Send pending",
  staleOwnLock: "↑ Lock left on this PC", lockedOther: "🔒 Playing elsewhere", playingHere: "● Playing here",
  waiting: "… Saves arriving", conflict: "⚠ Conflict", unreachable: "⚠ Folder unreachable",
};
function syncLabel(s: SyncStatus) {
  return s.state === "lockedOther" && s.lockMachine ? `🔒 Playing on ${s.lockMachine}` : SYNC_LABEL[s.state] ?? s.state;
}
const when = (t: string) => (t ? new Date(t).toLocaleString([], { weekday: "short", month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" }) : "");

/** Play: a synced player checks the folder and takes the lock first (up to ~20 s). */
/** The checks turned on for before Play; true to go on. A failed check asks "Play anyway?". */
async function preflight(p: Player): Promise<boolean> {
  modal(h("h2", {}, "Checking your PC"), h("p", { class: "muted" }, "The checks turned on under Options & paths."), h("div", { class: "spinner" }));
  let res: Check[];
  try {
    res = await api.checks([], installOf(p)?.id, true);
  } finally {
    closeModal();
  }
  for (const c of res) checkResults[c.id] = c;
  const bad = res.filter((c) => c.status === "bad");
  if (!bad.length) return true;
  return new Promise((resolve) => {
    const done = (v: boolean) => { closeModal(); resolve(v); };
    modal(h("h2", {}, "Before you play"), ...bad.map((c) => checkRow(c, installOf(p)?.id)),
      h("p", { class: "muted small" }, "Fix it here or under Tools, or play anyway."),
      h("div", { class: "row" }, h("span", { class: "spacer" }), btn("Cancel", () => done(false)), btn("Play anyway", () => done(true), "b primary")));
  });
}

async function playFlow(c: PlayerCard) {
  const p = c.player;
  if (!(await preflight(p))) return;
  if (!p.syncId) return startRun(() => api.play(p.id));
  modal(h("h2", {}, `Starting ${p.name}`), h("p", {}, "Checking the sync folder and taking the lock so no other PC starts this player. This takes about 15 seconds."), h("div", { class: "spinner" }));
  let r;
  try {
    r = await api.syncPrepare(p.id);
  } catch (e) {
    closeModal();
    throw e;
  }
  if (!r.ready) {
    await refresh();
    return syncDialog(p, r.status);
  }
  closeModal();
  await startRun(() => api.play(p.id));
  if (r.notes.length) toast(r.notes.join(" "));
}

function syncPanel(c: PlayerCard) {
  const s = c.sync!;
  const p = c.player;
  return h("div", { class: `syncpanel s-${s.state}` },
    h("span", {}, h("b", {}, syncLabel(s)), s.state === "inSync" ? null : h("span", { class: "muted" }, ` ${s.detail}`)),
    h("span", { class: "spacer" }),
    s.state === "conflict" || s.state === "lockedOther" || s.state === "unreachable" ? btn("Details…", () => syncDialog(p, s)) : null,
    btn("Sync now", () => syncNowFlow(p), "b", { disabled: !!S.running }),
    btn("History", () => syncHistory(p)));
}

/** Sync now; a conflict found on the way opens the keep-which-side dialog. */
async function syncNowFlow(p: Player) {
  try {
    const r = await api.syncNow(p.id);
    await refresh();
    return r;
  } catch (e) {
    await refresh();
    const s = S.players.find((x) => x.player.id === p.id)?.sync;
    if (s?.state === "conflict") return syncDialog(p, s);
    throw e;
  }
}

/** Why Play can't go ahead, and what to do about it. */
function syncDialog(p: Player, s: SyncStatus) {
  const retry = btn("Retry", () => { closeModal(); const c = S.players.find((x) => x.player.id === p.id); if (c) return playFlow(c); });
  const later = btn("Decide later", closeModal);
  if (s.state === "conflict") {
    const names = [...new Set(s.sides.flatMap((x) => x.slots.map((y) => y.name)))].sort();
    const head = h("tr", {}, h("th", {}, "Slot"), ...s.sides.map((x) => h("th", {}, x.thisPc && x.id === "local" ? `This PC (${x.machine})` : `${x.machine}${x.created ? ` · ${when(x.created)}` : ""}`)));
    const rows = names.map((n) => h("tr", {}, h("td", {}, n), ...s.sides.map((x) => {
      const y = x.slots.find((z) => z.name === n);
      const differs = new Set(s.sides.map((o) => o.slots.find((z) => z.name === n)?.hash ?? "")).size > 1;
      return h("td", { class: differs ? "differs" : "" }, y ? `${y.title ?? "?"} · ${pct(y.percent)}` : h("span", { class: "muted" }, "—"));
    })));
    const furthest = h("tr", {}, h("td", {}, h("b", {}, "Furthest save")), ...s.sides.map((x) => h("td", {}, h("b", {}, pct(x.furthest)))));
    modal(h("h2", {}, `${p.name}: choose which saves to keep`),
      h("p", {}, "Both this PC and another PC have saves the other doesn't, so they can't be combined. Keep one side as a whole. The other side's saves go into this PC's archive, so you can still restore any of them into a slot later."),
      h("table", { class: "conflict" }, h("thead", {}, head), h("tbody", {}, ...rows, furthest)),
      h("div", { class: "row" }, h("span", { class: "spacer" }), later,
        ...s.sides.map((x) => btn(`${x.suggested ? "★ " : ""}Keep ${x.id === "local" ? "this PC's" : `${x.machine}'s`} saves`, async () => {
          const r = await api.syncResolve(p.id, x.id); closeModal(); await refresh(); return r;
        }, x.suggested ? "b primary" : "b"))),
      h("p", { class: "muted small" }, "★ marks the side with the furthest save. Highlighted slots differ between the sides."));
    return;
  }
  if (s.state === "lockedOther") {
    const confirmBox = h("input", { placeholder: "Type the player's name", style: "flex:1;min-width:220px" }) as HTMLInputElement;
    modal(h("h2", {}, `${p.name} is in use`), h("p", {}, s.detail),
      h("p", { class: "muted" }, "Only one PC can play a player at a time. Wait until the other PC closes the game, then press Play again."),
      h("div", { class: "row" }, h("span", { class: "spacer" }), btn("Close", closeModal), retry),
      h("h3", {}, "Force unlock"),
      h("p", { class: "muted small" }, `Only if ${s.lockMachine || "the other PC"} crashed or lost its connection. Saves it made since its last sync will show up as a conflict when it comes back, and you'll choose which to keep.`),
      h("div", { class: "row" }, confirmBox, btn("Force unlock", async () => { const r = await api.syncForceUnlock(p.id, confirmBox.value); closeModal(); await refresh(); return r; }, "b danger")));
    return;
  }
  if (s.state === "unreachable") {
    modal(h("h2", {}, "Sync folder unreachable"), h("p", {}, s.detail),
      h("p", { class: "muted" }, "A synced player can't start without the folder, because the launcher can't check whether another PC is playing it. Start the cloud app or reconnect the drive, then retry. Or stop syncing this player to play it on this PC only."),
      h("div", { class: "row" }, h("span", { class: "spacer" }), btn("Close", closeModal),
        btn("Stop syncing this player", async () => { if (!await ask(`Stop syncing ${p.name} on this PC? Its saves stay here; nothing in the sync folder changes.`)) return; await api.syncStop(p.id); closeModal(); await refresh(); return "Sync stopped for this player."; }), retry));
    return;
  }
  modal(h("h2", {}, s.state === "waiting" ? "Saves still arriving" : "Can't start yet"), h("p", {}, s.detail),
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn("Close", closeModal), retry));
}

async function syncHistory(p: Player) {
  const items = await api.syncHistory(p.id);
  const kind: Record<string, string> = { session: "Session", share: "Shared", resolve: "Conflict resolved", "sync-now": "Sync now" };
  modal(h("div", { class: "modal-head" }, h("h2", {}, `${p.name}: sync history`), h("span", { class: "spacer" }), btn("Close", closeModal)),
    items.length
      ? h("table", { class: "hist" },
        h("thead", {}, h("tr", {}, h("th", {}, "When"), h("th", {}, "PC"), h("th", {}, "What"), h("th", {}, "Session"), h("th", {}, "Furthest"))),
        h("tbody", {}, ...items.map((i) => h("tr", { class: i.isBase ? "base" : "" },
          h("td", {}, when(i.manifest.created), i.isBase ? h("span", { class: "badge" }, "this PC's saves") : null),
          h("td", {}, i.manifest.machine, i.thisPc ? h("span", { class: "muted" }, " (this PC)") : null),
          h("td", {}, kind[i.manifest.kind] ?? i.manifest.kind, h("div", { class: "muted small" }, i.manifest.summary)),
          h("td", {}, i.manifest.sessionStart ? `${when(i.manifest.sessionStart)} → ${i.manifest.sessionEnd ? new Date(i.manifest.sessionEnd).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }) : "?"}` : ""),
          h("td", {}, pct(i.manifest.furthest))))))
      : h("p", { class: "muted" }, "Nothing in the sync folder yet."));
}

async function shareFlow(p: Player) {
  await api.syncShare(p.id);
  closeModal();
  await refresh();
  return `${p.name} is now in the sync folder. Its saves go there after each session, and the other PC can Join it under Options & paths.`;
}

function syncSection(p: Player): HTMLElement[] {
  if (!S.config.syncFolder) return [h("h3", {}, "Sync"), h("p", { class: "muted small" }, "Sync is off. Choose a sync folder under Paths & import to share this player's saves with another PC.")];
  if (!p.syncId) return [h("h3", {}, "Sync"), h("p", { class: "muted small" }, "Shares only this player's game saves through the sync folder. Settings and backups stay on each PC."),
    h("div", { class: "row" }, btn("Share this player", () => shareFlow(p), "b primary"))];
  return [h("h3", {}, "Sync"), h("p", { class: "muted small" }, `Synced as ${p.syncId}.`),
    h("div", { class: "row" },
      btn("Sync now", () => { closeModal(); return syncNowFlow(p); }),
      btn("History", () => syncHistory(p)),
      btn("Stop syncing", async () => { if (!await ask(`Stop syncing ${p.name} on this PC? Its saves stay here; nothing in the sync folder changes.`)) return; await api.syncStop(p.id); closeModal(); await refresh(); return "Sync stopped for this player."; }))];
}

function viewSync(m: HTMLElement) {
  const d = { folder: S.config.syncFolder, name: S.config.machineName };
  const name = h("input", { value: d.name, oninput: (e: Event) => (d.name = (e.target as HTMLInputElement).value) });
  m.append(h("h3", {}, "Sync between PCs (optional)"),
    h("div", { class: "panel" },
      h("p", { class: "muted small" }, "Off until you choose a folder. Pick one both PCs can see (Dropbox, Google Drive, a mapped drive); the cloud app moves the files. Only the game saves of players you share are synced, and a player can only be played on one PC at a time."),
      field("Sync folder", ...pathInput(d.folder, (v) => (d.folder = v))), field("This PC's name", name),
      h("div", { class: "row" },
        S.config.syncFolder ? btn("Turn sync off", async () => { if (!await ask("Turn sync off on this PC? Shared players can't start until it's back on or you stop syncing them.")) return; await api.setSync("", d.name); await refresh(); return "Sync is off."; }) : null,
        h("span", { class: "spacer" }),
        btn("Open sync log", () => api.open(`${S.root}\\logs\\sync.log`)),
        btn("Save", async () => { await api.setSync(d.folder, d.name); await refresh(); return d.folder ? "Sync folder saved. Now share a player below: until then nothing is copied there." : "Sync is off."; }, "b primary"))));
  if (!S.config.syncFolder) return;
  const unshared = S.players.filter((x) => !x.player.syncId);
  if (unshared.length) {
    m.append(h("h3", {}, "Players on this PC not in the sync folder"), h("div", { class: "panel", id: "unshared" },
      h("p", { class: "muted small" }, "Sync copies only shared players. Share one here to put its game saves in the sync folder; the other PC then Joins it below."),
      ...unshared.map((x) => h("div", { class: "row" }, h("span", { class: "dot", style: `background:${x.player.color}` }), h("span", {}, x.player.name),
        h("span", { class: "muted small" }, x.saves ? `${x.saves} saves` : "no saves yet"), h("span", { class: "spacer" }),
        btn("Share", () => shareFlow(x.player), "b primary", { "data-share": x.player.id })))));
  }
  const list = h("div", {}, h("p", { class: "muted" }, "Reading the sync folder…"));
  m.append(h("h3", {}, "Shared players in the sync folder"), h("div", { class: "panel" }, list));
  void api.syncRemote().then((rs) => {
    const unlinked = S.players.filter((x) => !x.player.syncId);
    list.replaceChildren(rs.length
      ? h("table", {}, h("thead", {}, h("tr", {}, h("th", {}, "Player"), h("th", {}, "Latest"), h("th", {}, "On this PC"), h("th", {}))),
        h("tbody", {}, ...rs.map((r) => {
          const local = S.players.find((x) => x.player.syncId === r.syncId);
          const target = h("select", {}, h("option", { value: "" }, "as a new player"), ...unlinked.map((x) => h("option", { value: x.player.id }, `into ${x.player.name}`))) as HTMLSelectElement;
          return h("tr", {},
            h("td", {}, r.name, h("div", { class: "muted small" }, `shared by ${r.createdBy}`)),
            h("td", {}, r.latest ? `${r.latest.machine} · ${when(r.latest.created)} · ${pct(r.latest.furthest)}` : "no saves yet", r.lockedBy ? h("div", { class: "muted small" }, `🔒 playing on ${r.lockedBy}`) : null),
            h("td", {}, local ? local.player.name : h("span", { class: "muted" }, "not joined")),
            h("td", {}, local ? null : h("span", { class: "row" }, target, btn("Join", async () => {
              const id = await api.syncJoin(r.syncId, target.value || undefined);
              await api.selectPlayer(id);
              await refresh();
              return "Joined. The saves come in when you press Play or Sync now.";
            }, "b primary"))));
        })))
      : h("p", { class: "muted" }, "No shared players yet. Share one above."));
  }).catch((e) => list.replaceChildren(h("p", { class: "warn" }, String(e))));
}

// ---------- archive ----------
let showAuto = false;
async function openArchive(playerId: string, tab: "saves" | "backups" | "slots" = "saves") {
  const A = await api.archive(playerId);
  const body = h("div");
  const others = S.players.filter((x) => x.player.id !== playerId);
  const confirmName = () => (A.player.locked ? prompt(`${A.player.name} is locked. Type the name to confirm:`) ?? "" : undefined);
  const renderSaves = () => {
    body.replaceChildren();
    body.append(h("div", { class: "row" },
      h("label", { class: "inline" }, h("input", { type: "checkbox", checked: showAuto, onchange: (e: Event) => { showAuto = (e.target as HTMLInputElement).checked; renderSaves(); } }), "Show autosaves"),
      h("span", { class: "spacer" }), btn("Open library folder", () => api.open(A.libraryDir))));
    const items = A.items.filter((i) => showAuto || !i.autosave);
    const groups = new Map<string, typeof items>();
    for (const i of [...items].sort((a, b) => a.order - b.order || b.entry.info.saved.localeCompare(a.entry.info.saved))) {
      if (!groups.has(i.group)) groups.set(i.group, []);
      groups.get(i.group)!.push(i);
    }
    if (!items.length) body.append(h("p", { class: "muted" }, "No archived saves yet. They are archived each time the game closes, or with Back up now."));
    for (const [g, list] of groups) {
      body.append(h("h3", {}, g));
      const t = h("table", { class: "saves" },
        h("colgroup", {}, h("col"), h("col", { style: "width:70px" }), h("col", { style: "width:92px" }), h("col", { style: "width:132px" }), h("col", { style: "width:250px" })),
        h("tr", {}, ...["Mission", "%", "Slot", "Saved", ""].map((x) => h("th", {}, x))));
      for (const i of list) {
        const inf = i.entry.info;
        const own = Number(inf.slot.slice(4));
        t.append(h("tr", {},
          h("td", {}, inf.title ?? "?", i.autosave ? h("span", { class: "badge auto" }, "autosave") : null, i.inSlot ? h("span", { class: "badge slot" }, `in ${i.inSlot}`) : null,
            i.pinned ? h("span", { class: "badge" }, "pinned") : null, i.note ? h("div", { class: "muted small" }, i.note) : null),
          h("td", {}, pct(inf.percent)), h("td", {}, inf.slot),
          h("td", { class: "small" }, inf.saved.replace("T", " ").slice(0, 16), inf.install ? h("div", { class: "muted" }, inf.install) : null),
          h("td", {}, h("div", { class: "row" },
            btn("Restore…", async () => {
              const s = prompt(`Restore "${inf.title}" into which slot number? Its own is ${own}; another slot is experimental. Every slot is archived and the saves folder zipped first.`, String(own));
              if (s === null || s.trim() === "") return;
              const n = Number(s);
              if (!Number.isInteger(n) || n < 0 || n > 99) return "Not a slot number.";
              const r = await api.restoreSave(playerId, i.entry.id, n === own ? null : n, confirmName());
              await openArchive(playerId);
              return r;
            }),
            btn(i.pinned ? "Unpin" : "Pin", async () => { await api.setSaveNote(playerId, i.entry.id, undefined, !i.pinned); await openArchive(playerId); }),
            btn("Note", async () => { const n = prompt("Note", i.note); if (n !== null) { await api.setSaveNote(playerId, i.entry.id, n); await openArchive(playerId); } }),
            others.length
              ? h("select", { onchange: (e: Event) => { const to = (e.target as HTMLSelectElement).value; if (to) void run(async () => { await api.copySave(playerId, i.entry.id, to); return "Copied into the other player's library."; }); } },
                h("option", { value: "" }, "Copy to…"), ...others.map((o) => h("option", { value: o.player.id }, o.player.name)))
              : null,
            btn("Folder", () => api.open(i.entry.dir))))));
      }
      body.append(t);
    }
    if (A.unmatched.length) {
      body.append(h("h3", {}, "Not in the chapter list"));
      for (const mission of A.unmatched) {
        body.append(h("div", { class: "row" }, h("span", {}, mission), h("span", { class: "spacer" }),
          h("select", { onchange: (e: Event) => { const c = (e.target as HTMLSelectElement).value; if (c) void run(async () => { await api.assignChapter(mission, c); await openArchive(playerId); }); } },
            h("option", { value: "" }, "Assign to chapter…"), ...A.chapters.map((c) => h("option", { value: c }, c)))));
      }
    }
  };
  const renderBackups = () => {
    body.replaceChildren(h("div", { class: "row" }, h("span", { class: "muted" }, `Newest ${S.config.backupKeep} kept, plus pinned ones.`), h("span", { class: "spacer" }), btn("Open backups folder", () => api.open(A.backupsDir))));
    const t = h("table", {}, h("tr", {}, h("th", {}, "Zip"), h("th", {}, "Size"), h("th", {})));
    for (const [name, size, pinned] of A.backups) {
      t.append(h("tr", {}, h("td", {}, name, pinned ? h("span", { class: "badge" }, "pinned") : null), h("td", {}, `${(size / 1048576).toFixed(1)} MB`),
        h("td", {}, h("div", { class: "row" },
          btn(pinned ? "Unpin" : "Pin", async () => { await api.pinBackup(playerId, name, !pinned); await openArchive(playerId, "backups"); }),
          btn("Restore whole folder", async () => {
            if (!await ask(`Replace ${A.player.name}'s saves folder with ${name}? The current folder is zipped and archived first, then moved to _to_delete.`)) return;
            const r = await api.restoreBackup(playerId, name, confirmName());
            await openArchive(playerId, "backups");
            return r;
          })))));
    }
    body.append(t);
  };
  const renderSlots = () => {
    body.replaceChildren(h("div", { class: "row" }, h("span", { class: "muted small" }, A.savesDir), h("span", { class: "spacer" }), btn("Open saves folder", () => api.open(A.savesDir))));
    const t = h("table", {}, h("tr", {}, ...["Slot", "%", "Title", "Version"].map((x) => h("th", {}, x))));
    for (const s of A.slots) t.append(h("tr", {}, h("td", {}, s.name), h("td", {}, pct(s.info?.percent)), h("td", {}, s.info?.title ?? "?"), h("td", {}, `v${s.version}`)));
    body.append(t);
  };
  // The open view's button is coloured.
  const tabs: Record<string, [HTMLElement, () => void]> = {};
  const show = (k: string) => {
    for (const [name, [b]] of Object.entries(tabs)) b.classList.toggle("primary", name === k);
    tabs[k][1]();
  };
  for (const [k, label, render] of [["slots", "Live slots", renderSlots], ["saves", "All saves", renderSaves], ["backups", "Backups", renderBackups]] as const)
    tabs[k] = [btn(label, () => show(k), "b", { "data-tab": k }), render];
  modal(h("div", { class: "row modal-head" }, h("h2", {}, `${A.player.name}: saves`), h("span", { class: "spacer" }),
    tabs.slots[0], tabs.saves[0], tabs.backups[0], btn("Close", closeModal)), body);
  show(tab);
}

// ---------- settings ----------
function viewSettings(m: HTMLElement) {
  if (!settingsInstall) settingsInstall = S.config.defaultInstall;
  m.append(h("h2", {}, "Settings"));
  const list = h("div", { class: "list" });
  list.append(h("div", { class: "muted small" }, "Profiles (all players)"));
  for (const p of S.profiles)
    list.append(h("button", { class: `b ${settingsTarget?.kind === "profile" && settingsTarget.id === p.id ? "on" : ""}`, onclick: () => { settingsTarget = { kind: "profile", id: p.id }; render(); } },
      p.name, p.id === S.config.defaultProfile ? h("span", { class: "badge" }, "default") : null));
  list.append(btn("+ New profile", async () => {
    const n = prompt("Profile name");
    if (!n) return;
    const p = await api.saveProfile({ version: 1, id: "", name: n, values: {} }, false);
    settingsTarget = { kind: "profile", id: p.id };
    await refresh();
  }));
  list.append(btn("+ From a preset…", () => presetDialog(), "b", { id: "from-preset" }));
  list.append(btn("+ Import from other installs…", () => importIniDialog(), "b", { id: "import-ini" }));
  list.append(btn("+ From a settings.ini…", async () => {
    const f = await pickFile(undefined, ["ini"]);
    if (!f) return;
    const n = prompt("Profile name", "Imported");
    if (!n) return;
    const p = await api.importProfile(n, f);
    settingsTarget = { kind: "profile", id: p.id };
    await refresh();
  }));
  list.append(h("div", { class: "muted small", style: "margin-top:12px" }, "ReShade profiles (DLSS 5)"));
  for (const r of S.reshadeProfiles ?? [])
    list.append(h("button", { class: `b ${settingsTarget?.kind === "reshade" && settingsTarget.id === r.id ? "on" : ""}`, "data-reshade": r.id, onclick: () => { settingsTarget = { kind: "reshade", id: r.id }; render(); } }, r.name));
  list.append(btn("+ New ReShade profile…", () => newReshadeDialog(), "b", { id: "new-reshade" }));
  list.append(h("div", { class: "muted small", style: "margin-top:12px" }, "Player overrides"));
  for (const c of S.players)
    list.append(h("button", { class: `b ${settingsTarget?.kind === "player" && settingsTarget.id === c.player.id ? "on" : ""}`, onclick: () => { settingsTarget = { kind: "player", id: c.player.id }; render(); } }, c.player.name));
  const right = h("div");
  m.append(h("div", { class: "split" }, list, right));
  void renderEditor(right).catch((e) => toast(String(e), true));
}

async function renderEditor(el: HTMLElement) {
  if (settingsTarget?.kind === "reshade") {
    reshadeEditor(el, settingsTarget.id);
    return;
  }
  const instSel = h("select", { onchange: (e: Event) => { settingsInstall = (e.target as HTMLSelectElement).value; render(); } },
    ...S.config.installs.map((i) => h("option", { value: i.id, selected: i.id === settingsInstall }, i.name)));
  if (!S.config.installs.length) {
    el.append(h("p", { class: "warn" }, "Add an install first (Installs): each layer version describes its own settings."));
    return;
  }
  el.append(h("div", { class: "row" }, h("span", { class: "muted" }, "Keys and descriptions from"), instSel,
    btn("Read schema from a settings.ini…", async () => {
      const f = await pickFile(undefined, ["ini"]);
      if (!f) return;
      const n = await api.setSchemaSource(settingsInstall, f);
      render();
      return `${n} keys read.`;
    })));
  if (!settingsTarget) {
    el.append(h("p", { class: "muted" }, "Pick a profile or a player."));
    return;
  }
  const schema: Schema | null = settingsInstall ? await api.schema(settingsInstall) : null;
  if (!schema) {
    el.append(h("p", { class: "warn" }, "No settings schema for this install yet. Point to a settings.ini this layer version wrote (button above), or play once: the launcher reads the file the layer writes."));
    return;
  }
  const inst = S.config.installs.find((i) => i.id === settingsInstall);
  const envSet = new Set((inst?.extraEnv ?? []).map((l) => l.split("=")[0].trim()));
  const target = settingsTarget as { kind: "profile" | "player"; id: string };
  const player = target.kind === "player" ? S.players.find((c) => c.player.id === target.id)?.player : undefined;
  const profileId = target.kind === "profile" ? target.id : player?.profile || S.config.defaultProfile;
  const profile: Profile | undefined = S.profiles.find((p) => p.id === profileId);
  if (target.kind === "profile" ? !profile : !player) {
    el.append(h("p", { class: "muted" }, "Not found."));
    return;
  }
  const values: Record<string, string> = target.kind === "profile" ? { ...(profile?.values ?? {}) } : { ...(player?.overrides ?? {}) };
  const save = async () => {
    if (target.kind === "profile" && profile) await api.saveProfile({ ...profile, values }, false);
    else if (player) await api.updatePlayer({ ...player, overrides: values });
    await refresh();
  };
  const rows: [KeyInfo, HTMLElement][] = [];
  const filter = () => {
    const q = settingsSearch.toLowerCase();
    for (const [k, r] of rows) r.style.display = !q || `${k.key} ${k.label} ${k.description}`.toLowerCase().includes(q) ? "" : "none";
  };
  el.append(h("div", { class: "row", style: "margin:10px 0" },
    h("h3", { style: "margin:0" }, target.kind === "profile" ? `Profile: ${profile?.name}` : `${player?.name}: overrides${profile ? ` on ${profile.name}` : " (no profile chosen)"}`),
    h("span", { class: "spacer" }),
    h("input", { placeholder: "Search", value: settingsSearch, oninput: (e: Event) => { settingsSearch = (e.target as HTMLInputElement).value; filter(); } }),
    target.kind === "profile" && profile ? btn("Make default", async () => { await api.saveProfile(profile, true); await refresh(); }) : null,
    target.kind === "profile" && profile ? btn("Rename", async () => { const n = prompt("Name", profile.name); if (n) { await api.saveProfile({ ...profile, name: n, values }, false); await refresh(); } }) : null,
    target.kind === "profile" && profile ? btn("Duplicate", async () => {
      const n = prompt("Name of the copy", `${profile.name} copy`);
      if (!n) return;
      const c = await api.saveProfile({ ...profile, id: "", name: n, values: { ...values }, options: { ...(profile.options ?? {}) } }, false);
      settingsTarget = { kind: "profile", id: c.id };
      await refresh();
    }, "b", { id: "profile-duplicate" }) : null,
    target.kind === "profile" && profile ? btn("Delete", async () => { if (await ask(`Delete profile ${profile.name}? (moved to _to_delete)`)) { await api.deleteProfile(profile.id); settingsTarget = null; await refresh(); } }, "b danger") : null));
  if (target.kind === "profile" && profile) el.append(profileLinks(profile, inst));
  for (const section of schema.sections) {
    el.append(h("h3", {}, `[${section}]`));
    for (const k of schema.keys.filter((x) => x.section === section)) {
      const own = values[k.key];
      const fromProfile = profile?.values[k.key];
      const shown = own ?? (target.kind === "player" ? fromProfile : undefined) ?? "default";
      const source = own !== undefined ? (target.kind === "player" ? "override" : "profile") : target.kind === "player" && fromProfile !== undefined ? "profile" : "layer default";
      const envWins = !!k.env && envSet.has(k.env);
      const set = (v: string) => {
        if (v === "default" && target.kind === "profile") delete values[k.key];
        else values[k.key] = v;
        void run(save);
      };
      const input = k.values.length
        ? h("select", { disabled: envWins, onchange: (e: Event) => set((e.target as HTMLSelectElement).value) }, ...k.values.map((v) => h("option", { value: v, selected: v === shown }, v)))
        : h("input", { value: shown, title: k.valuesText, disabled: envWins, onchange: (e: Event) => set((e.target as HTMLInputElement).value) });
      const row = h("div", { class: "key" },
        h("div", {}, h("b", {}, k.label), h("span", { class: "muted small" }, `  ${k.key}`), h("div", { class: "desc" }, k.description),
          h("div", { class: "desc" }, k.takesEffect, k.env ? ` · ${k.env} wins` : "", !k.values.length && k.valuesText ? ` · ${k.valuesText}` : "")),
        h("div", {}, input,
          h("div", { class: `src ${source === "override" ? "override" : source === "profile" ? "profile" : ""}` }, envWins ? "set by the install (environment wins)" : source),
          target.kind === "player" && own !== undefined ? btn("Clear override", () => { delete values[k.key]; return save(); }) : null));
      rows.push([k, row]);
      el.append(row);
    }
  }
  const unknown = Object.keys(values).filter((k) => !schema.keys.some((x) => x.key === k));
  if (unknown.length) {
    el.append(h("h3", {}, `Not used by ${inst?.name}`));
    for (const k of unknown) el.append(h("div", { class: "key unused" }, h("div", {}, h("b", {}, k)), h("div", {}, values[k], btn("Remove", () => { delete values[k]; return save(); }))));
  }
  filter();
  // The editor is filled after an await: put the scroll position back once it is there.
  const main = document.querySelector("main");
  if (main && restoreScroll !== null) main.scrollTop = restoreScroll;
}

// ---------- installs ----------
const blankInstall = (): Install => ({ id: "", name: "", kind: S.kinds.includes("vodka") ? "vodka" : S.kinds[0] ?? "", exe: "", cacheDir: "", shaderReplace: "", dlssPath: "", streamlineDir: "", sdlPath: "", console: "", extraEnv: [], options: {} });

function viewInstalls(m: HTMLElement) {
  m.append(h("div", { class: "row" }, h("h2", {}, "Installs"), h("span", { class: "spacer" }),
    btn("Detect from a folder…", async () => {
      const f = await pickFolder();
      if (!f) return;
      showFound((await api.findInstalls(f)).filter((d) => !d.known), `Nothing new found in ${f}. Pick the layer's folder, its portable folder or target\\release.`);
    }, "b primary"),
    btn("Find installs next to the launcher", () => findDialog(), "b", { id: "find-installs" }),
    btn("Add", () => { editingInstall = blankInstall(); render(); })));
  const t = h("table", {}, h("tr", {}, ...["Name", "Kind", "Cache", "Status", ""].map((x) => h("th", {}, x))));
  for (const v of S.installs) {
    const i = v.install;
    t.append(h("tr", {}, h("td", {}, i.name, i.id === S.config.defaultInstall ? h("span", { class: "badge" }, "default") : null),
      h("td", {}, i.kind), h("td", { class: "small" }, i.cacheDir, v.sharesCacheWith.length ? h("div", { class: "muted" }, `shared with ${v.sharesCacheWith.join(", ")}`) : null),
      h("td", { class: "small" }, v.problems.length ? h("span", { class: "bad" }, v.problems.join(" ")) : h("span", { class: "ok" }, "OK"), ...(v.warnings ?? []).map((w) => h("div", { class: "warn" }, `⚠ ${w}`)), v.hasSchema ? null : h("div", { class: "muted" }, "no settings schema yet")),
      h("td", {}, h("div", { class: "row" },
        btn("Edit", () => { editingInstall = { ...i, extraEnv: [...i.extraEnv], options: { ...(i.options ?? {}) } }; render(); }),
        btn("Duplicate", () => { editingInstall = { ...i, id: "", name: `${i.name} copy`, extraEnv: [...i.extraEnv], options: { ...(i.options ?? {}) } }; render(); }),
        btn("Check", () => afterAddInstall(i, false)),
        btn("Folder", () => api.open(i.exe)),
        btn("Remove", async () => { if (await ask(`Remove ${i.name} from the list? Its files stay.`)) { await api.removeInstall(i.id); await refresh(); } }, "b danger")))));
  }
  if (!S.installs.length) t.append(h("tr", {}, h("td", { colspan: "5", class: "muted" }, "No installs yet. Use Detect from a folder, Find installs or Add.")));
  m.append(t);
  if (editingInstall) m.append(installForm(editingInstall));
}

/** "Find installs next to the launcher": every install found, with progress, and a switch to
 *  also look one folder further up (remembered). */
async function findDialog(wider = S.config.findInstallsWider ?? false) {
  const up = (p: string, n: number) => { let x = p.replace(/[\\/]+$/, ""); for (let i = 0; i < n; i++) x = x.replace(/[\\/][^\\/]*$/, ""); return x; };
  const near = up(S.exeDir, 1);
  const further = up(S.exeDir, 2);
  const list = h("div", { id: "find-results" });
  const bar = h("div", { style: "width:0%" });
  const status = h("div", { class: "muted small", id: "find-status" }, "Looking…");
  const box = h("input", { type: "checkbox", id: "find-wider", checked: wider, onchange: () => void run(() => findDialog((box as HTMLInputElement).checked)) });
  modal(h("h2", {}, "Installs next to the launcher"),
    h("p", { class: "muted small" }, `Looks in larp* and vodka* folders inside ${S.exeDir} and beside it in ${near}.`),
    h("label", { class: "check", style: "display:flex;gap:8px" }, box, h("span", {}, `Also look one folder further up (${further})`)),
    h("div", { class: "bar", id: "find-bar", style: "margin:10px 0 4px" }, bar), status, list,
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn("Close", closeModal)));
  findProgress = (done, total, folder) => {
    bar.style.width = `${total ? (done / total) * 100 : 100}%`;
    status.textContent = folder ? `${done + 1} of ${total}: ${folder}` : `${total} folder${total === 1 ? "" : "s"} searched`;
  };
  const found = await api.findInstalls(undefined, wider);
  findProgress = null;
  bar.style.width = "100%";
  if (!document.body.contains(list)) return;
  const use = (f: Detected) => { editingInstall = f.install; detectedNotes = f; closeModal(); view = "installs"; render(); };
  list.replaceChildren(...(found.length ? found.map((f) => h("div", { class: "row", "data-found": f.install.name },
    h("span", {}, h("b", {}, f.install.name), ` · ${f.install.kind} · ${f.layout}`, f.known ? h("span", { class: "badge" }, "already added") : null, h("div", { class: "muted small" }, f.install.exe)),
    h("span", { class: "spacer" }), f.known ? null : btn("Use", () => use(f), "b primary")))
    : [h("p", { class: "muted" }, wider ? "No installs found." : "No installs found. Tick the box above to look one folder further up.")]));
  status.textContent = `${found.length} install${found.length === 1 ? "" : "s"} found, ${found.filter((f) => !f.known).length} not added yet.`;
}
let findProgress: ((done: number, total: number, folder: string) => void) | null = null;
void listen<{ done: number; total: number; folder: string }>("find-progress", (ev) => findProgress?.(ev.payload.done, ev.payload.total, ev.payload.folder));

let detectedNotes: Detected | null = null;
function showFound(found: Detected[], none: string) {
  if (!found.length) return none;
  const use = (f: Detected) => { editingInstall = f.install; detectedNotes = f; closeModal(); render(); };
  if (found.length === 1) { use(found[0]); return "Filled in from the folder. Check the fields, then Save."; }
  modal(h("h2", {}, "Found"), h("p", { class: "muted" }, "Pick one to fill in the form. Check it before saving."),
    ...found.map((f) => h("div", { class: "row" },
      h("span", {}, h("b", {}, f.install.name), ` · ${f.install.kind} · ${f.layout}`, h("div", { class: "muted small" }, f.install.exe)),
      h("span", { class: "spacer" }), btn("Use", () => use(f)))));
}

function installForm(d: Install) {
  const path = (k: "exe" | "cacheDir" | "shaderReplace" | "dlssPath" | "streamlineDir" | "sdlPath", file = false) =>
    pathInput(d[k], (v) => (d[k] = v), file, file ? ["exe"] : undefined);
  const name = h("input", { value: d.name, oninput: (e: Event) => (d.name = (e.target as HTMLInputElement).value) });
  d.options ??= {};
  const kind = h("select", { onchange: (e: Event) => { d.kind = (e.target as HTMLSelectElement).value; render(); } }, ...S.kinds.map((k) => h("option", { value: k, selected: k === d.kind }, k)));
  const opts = optionFields(d.kind, d.options, () => "Layer default");
  const consoleSel = h("select", { onchange: (e: Event) => (d.console = (e.target as HTMLSelectElement).value) },
    ...[["", "Layer default"], ["series-x", "Series X"], ["series-s", "Series S"]].map(([v, l]) => h("option", { value: v, selected: v === d.console }, l)));
  const env = h("textarea", { oninput: (e: Event) => (d.extraEnv = (e.target as HTMLTextAreaElement).value.split(/\r?\n/)) }, d.extraEnv.join("\n"));
  const mk = h("input", { type: "checkbox" }) as HTMLInputElement;
  return h("div", { class: "panel" }, h("h3", { style: "margin-top:0" }, d.id ? `Edit ${d.name}` : "New install"),
    field("Name", name), field("Kind", kind), field("Executable", ...path("exe", true)), field("Cache folder", ...path("cacheDir")),
    field("Shader replace", ...path("shaderReplace")), field("DLSS folder", ...path("dlssPath")), field("Streamline folder", ...path("streamlineDir")), field("SDL folder", ...path("sdlPath")),
    field("Console", consoleSel),
    opts.length ? h("h3", {}, "Launch options") : null,
    opts.length ? h("p", { class: "muted small" }, "Layer default leaves the variable unset. Players start at these and can change each one.") : null,
    ...opts,
    field("Extra environment (NAME=value per line)", env), field("Make default", mk),
    detectedNotes && detectedNotes.install === d ? h("div", { class: "detected" },
      h("div", { class: "small" }, h("b", {}, `Detected (${detectedNotes.layout} layout)`)),
      ...detectedNotes.found.map((x) => h("div", { class: "muted small" }, `✓ ${x}`)),
      ...detectedNotes.check.map((x) => h("div", { class: "warn small" }, `⚠ ${x}`)),
      detectedNotes.gameDir && !S.gameExeFound ? h("div", { class: "row small" }, `Game folder from the script: ${detectedNotes.gameDir}`,
        btn("Use it", async () => { await api.savePaths({ gameDir: detectedNotes!.gameDir!, gameExeName: S.config.gameExeName, playersRoot: S.config.playersRoot, backupKeep: S.config.backupKeep, saveManagerDir: S.config.saveManagerDir, theme: S.config.theme }); await refresh(); return "Game folder set."; })) : null) : null,
    h("p", { class: "muted small" }, "Changing a LARP_* value changes the warm-cache identity: the next start loads from the cache instead of starting warm."),
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn("Cancel", () => { editingInstall = null; detectedNotes = null; render(); }),
      btn("Save", async () => {
        const isNew = !d.id;
        const saved = await api.saveInstall(d, mk.checked);
        editingInstall = null;
        detectedNotes = null;
        await refresh();
        if (isNew) await afterAddInstall(saved, true);
      }, "b primary")));
}

const ICON: Record<string, string> = { ok: "✓", warn: "⚠", bad: "✗", info: "ℹ" };
const CLS: Record<string, string> = { ok: "ok", warn: "warn", bad: "bad", info: "muted" };

/** A check's result, with its fix button. */
function checkRow(c: Check, installId?: string, after?: () => void): HTMLElement {
  return h("div", { class: "checkrow", "data-check": c.id },
    h("div", { class: "row" }, h("span", { class: CLS[c.status] }, ICON[c.status]), h("b", {}, c.title), c.admin ? h("span", { class: "badge", title: "Its fix (or the check itself) needs administrator rights" }, "admin") : null,
      h("span", { class: "spacer" }),
      c.fix ? btn(c.fix, async () => {
        if (c.admin && !(await ask(`${c.fix}: Windows will ask for administrator rights.${c.reboot ? " It takes effect after a restart." : ""}`, "Continue"))) return;
        const r = await api.fix(c.id, installId);
        const again = await api.checks([c.id], installId);
        if (again[0]) checkResults[c.id] = again[0];
        after?.();
        return r;
      }, "b primary") : null),
    h("div", { class: "muted small" }, c.detail));
}

function fileRows(f: InstallFiles, exeDir: string): HTMLElement {
  const t = h("table", { class: "files" }, h("tr", {}, ...["", "Component", "Result", ""].map((x) => h("th", {}, x))));
  for (const r of f.files) {
    const cmd = `"${f.scriptsDir}\\${r.script}" "${exeDir}"`;
    t.append(h("tr", { "data-component": r.component }, h("td", { class: CLS[r.status] }, ICON[r.status]), h("td", {}, h("b", {}, r.label), r.required ? h("span", { class: "badge" }, "required") : null, h("div", { class: "muted small" }, r.purpose)),
      h("td", { class: "small" }, r.detail),
      h("td", {}, r.status === "ok" ? null : btn("Copy command", async () => { await navigator.clipboard.writeText(cmd); return `Copied: ${cmd}`; }, "b", { title: cmd }))));
  }
  return h("div", {}, checkRow(f.game), f.shaders ? checkRow(f.shaders) : null, t,
    h("p", { class: "muted small" }, "The launcher downloads nothing. The scripts in its scripts folder fetch each file from its publisher and check its SHA-256; run one, then check again."),
    h("div", { class: "row" }, btn("Open scripts folder", () => api.open(f.scriptsDir)), btn("Open install folder", () => api.open(exeDir))));
}

const exeFolder = (i: Install) => i.exe.replace(/[\\/][^\\/]*$/, "");

/** After an install is added (or Check is pressed): its files, then the PC checks that need administrator rights. */
async function afterAddInstall(inst: Install, added: boolean) {
  modal(h("h2", {}, `Checking ${inst.name}`), h("div", { class: "spinner" }));
  const f = await api.installFiles(inst.id).catch((e) => { closeModal(); throw e; });
  filesResult = f;
  if (!checkInfos.length) checkInfos = await api.checkList();
  const admin = checkInfos.filter((c) => c.admin);
  const adminBox = h("div", { id: "admin-checks" },
    h("p", { class: "muted small" }, `${admin.map((c) => c.title).join(", ")}: their fixes need administrator rights, so they don't run before Play unless you turn them on under Options & paths. Run them once now?`),
    h("div", { class: "row" }, btn("Run these checks", async () => {
      adminBox.replaceChildren(h("div", { class: "spinner" }));
      const res = await api.checks(admin.map((c) => c.id), inst.id);
      for (const c of res) checkResults[c.id] = c;
      adminBox.replaceChildren(...(res.length ? res.map((c) => checkRow(c, inst.id)) : [h("p", { class: "muted" }, "Nothing to check on this PC.")]));
    }, "b primary")));
  modal(h("h2", {}, added ? `${inst.name} added` : `${inst.name}`), h("h3", {}, "Install files"), fileRows(f, exeFolder(inst)),
    h("h3", {}, "PC checks that need administrator rights"), adminBox,
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn("Close", closeModal, "b primary")));
}

// ---------- paths & import ----------
function viewPaths(m: HTMLElement) {
  const c = { gameDir: S.config.gameDir, gameExeName: S.config.gameExeName, playersRoot: S.config.playersRoot, backupKeep: S.config.backupKeep, saveManagerDir: S.config.saveManagerDir, theme: S.config.theme };
  const keep = h("input", { type: "number", min: "1", value: c.backupKeep, oninput: (e: Event) => (c.backupKeep = Number((e.target as HTMLInputElement).value)) });
  const exeName = h("input", { value: c.gameExeName, oninput: (e: Event) => (c.gameExeName = (e.target as HTMLInputElement).value) });
  const theme = h("select", { onchange: (e: Event) => (c.theme = (e.target as HTMLSelectElement).value) }, ...["dark", "light"].map((t) => h("option", { value: t, selected: t === c.theme }, t)));
  m.append(h("h2", {}, "Paths & import"),
    h("div", { class: "panel" },
      field("Game folder", ...pathInput(c.gameDir, (v) => (c.gameDir = v))), field("Game exe name", exeName),
      field("Players folder", ...pathInput(c.playersRoot, (v) => (c.playersRoot = v))), field("Backups kept per player", keep),
      field("Save-manager folder (import; players can copy saves to its library)", ...pathInput(c.saveManagerDir, (v) => (c.saveManagerDir = v))), field("Theme", theme),
      h("p", { class: "muted small" }, `Launcher data: ${S.root} ${S.portable ? "(portable: paths inside the launcher folder are kept relative)" : "(not portable: put portable.flag beside the exe to keep everything there)"}`),
      h("div", { class: "row" }, h("span", { class: "spacer" }), btn("Save", async () => { await api.savePaths(c); await refresh(); return "Saved."; }, "b primary"))));
  m.append(launcherOptions());
  viewSync(m);
  const cur = current();
  m.append(h("h3", {}, `Import into ${cur ? cur.player.name : "(pick a player first)"}`));
  if (!cur) return;
  const id = cur.player.id;
  m.append(h("div", { class: "panel" },
    h("p", {}, "Saves folder: copies (never moves) a saves folder into this player. Pick the saves folder itself, or the 7952987A, data or portable folder that holds it. A junction is followed. The player's current saves are zipped, archived and moved to _to_delete first."),
    h("div", { class: "row" },
      btn("larp's default folder", async () => {
        const f = await api.defaultSavesFolder();
        if (!await ask(`Copy ${f} into ${cur.player.name}?`)) return;
        const r = await api.importSaves(id, f);
        await refresh();
        return r;
      }),
      btn("Choose a saves folder…", async () => {
        const f = await pickFolder();
        if (!f) return;
        const r = await api.importSaves(id, f);
        await refresh();
        return r;
      })),
    h("p", {}, "Save-manager library: copies saves.ps1's library entries (same hashes, so nothing is archived twice). saves.ps1 keeps working."),
    h("div", { class: "row" }, btn("Import library", async () => {
      const base = S.config.saveManagerDir || (await pickFolder());
      if (!base) return;
      const trimmed = base.replace(/[\\/]+$/, "");
      const lib = /[\\/]library$/i.test(trimmed) ? trimmed : `${trimmed}\\library`;
      const r = await api.importLibrary(id, lib);
      await refresh();
      return r;
    }))));
}

function launcherOptions(): HTMLElement {
  const o = { showFps: S.config.showFps ?? true, minimizeWhilePlaying: S.config.minimizeWhilePlaying ?? false, checksBeforePlay: { ...(S.config.checksBeforePlay ?? {}) } };
  const box = h("div", { class: "panel", id: "launcher-options" }, h("h3", { style: "margin-top:0" }, "Launcher options"));
  const tick = (label: string, on: boolean, set: (v: boolean) => void, note: string, id: string) =>
    h("label", { class: "check", style: "display:flex;gap:8px;margin:4px 0" }, h("input", { type: "checkbox", id, checked: on, onchange: (e: Event) => set((e.target as HTMLInputElement).checked) }), h("span", {}, label, h("span", { class: "muted small" }, ` · ${note}`)));
  box.append(
    tick("Show FPS and frame time while playing", o.showFps, (v) => (o.showFps = v), "from the layer's own log lines", "opt-fps"),
    tick("Minimize while playing", o.minimizeWhilePlaying, (v) => (o.minimizeWhilePlaying = v), "the launcher stays idle (no log, no progress) until the game exits, then reads the log", "opt-minimize"),
    h("h4", {}, "Checks before Play"));
  const list = h("div", { id: "before-play" });
  box.append(list, h("div", { class: "row" }, h("span", { class: "spacer" }), btn("Save", async () => { await api.saveLauncherOptions(o); await refresh(); return "Saved."; }, "b primary")));
  const fill = () => list.replaceChildren(...checkInfos.map((c) => {
    const on = o.checksBeforePlay[c.id] ?? !c.admin;
    return tick(c.title, on, (v) => (o.checksBeforePlay[c.id] = v), c.admin ? `${c.about} Off by default.` : c.about, `bp-${c.id}`);
  }));
  if (checkInfos.length) fill();
  else void api.checkList().then((l) => { checkInfos = l; fill(); });
  return box;
}

// ---------- mods ----------
async function modsDialog(playerId: string) {
  const v = await api.mods(playerId);
  const player = S.players.find((c) => c.player.id === playerId)?.player;
  if (!v.supported) {
    modal(h("h2", {}, "Mods"), h("p", {}, `${v.installName}'s layer doesn't load native mods.`), h("div", { class: "row" }, h("span", { class: "spacer" }), btn("Close", closeModal)));
    return;
  }
  const again = () => modsDialog(playerId);
  const reshade = async (scope: string) => {
    if (!(await ask("Experimental: ReShade is loaded by the layer like any mod, and has to hook Direct3D 12 before the game creates its device, which may not happen. Pick ReShade64.dll (from a ReShade install with add-on support), then any .addon64 files such as RenoDX. Remove it here if the game doesn't start.", "Pick files"))) return;
    const dll = await pickFile(undefined, ["dll"]);
    if (!dll) return;
    const addons = await pickFiles(["addon64"]);
    const r = await api.modsAddReshade(scope, playerId, dll, addons);
    await again();
    return `Added ${r.join(", ")}.`;
  };
  const table = (scope: string, files: ModFile[]) => {
    if (!files.length) return h("p", { class: "muted small" }, "Empty.");
    return h("table", { class: "mods", "data-scope": scope }, ...files.map((f) => h("tr", { "data-mod": f.name },
      h("td", {}, h("input", { type: "checkbox", checked: f.enabled, title: f.enabled ? "On: click to turn off (renamed .disabled)" : "Off", onchange: (e: Event) => run(async () => { await api.modSetEnabled(scope, playerId, f.name, (e.target as HTMLInputElement).checked); await again(); }) })),
      h("td", {}, f.name, f.kind === "addon" ? h("span", { class: "badge" }, "ReShade add-on") : null, !f.loadedByLayer && f.enabled && f.kind !== "addon" ? h("span", { class: "badge" }, "not loaded by the layer") : null),
      h("td", { class: "muted small" }, `${(f.bytes / 1024).toFixed(0)} KB`),
      h("td", {}, btn("Remove", async () => { if (!(await ask(`Move ${f.name} to _to_delete?`))) return; await api.modRemove(scope, playerId, f.name); await again(); }, "b danger")))));
  };
  const section = (scope: string, title: string, dir: string, files: ModFile[]) => h("div", { class: "panel", "data-scope": scope },
    h("div", { class: "row" }, h("b", {}, title), h("span", { class: "spacer" }),
      btn("Open folder", () => api.open(dir)),
      btn("Add files…", async () => { const f = await pickFiles(["dll", "asi", "ini", "json", "toml", "txt", "addon64"]); if (!f.length) return; await api.modsAdd(scope, playerId, f); await again(); }),
      btn("ReShade / RenoDX…", () => reshade(scope))),
    h("div", { class: "muted small" }, dir), table(scope, files));
  const modeLabel: Record<string, string> = { "": "the install's mods folder", player: "this player's folder, then the install's", off: "no mods (LARP_NO_MODS)" };
  modal(h("h2", {}, `Mods · ${player?.name ?? playerId}`),
    h("p", { class: "muted small" }, `Loaded at start: every .dll and .asi that is on. ${player?.name ?? "This player"} uses ${modeLabel[v.mode] ?? v.mode} (change it in the player's ⋯ dialog). Nothing is deleted: removed files go to _to_delete.`),
    section("install", `${v.installName}: mods folder (every player)`, v.installDir, v.installFiles),
    v.playerFolders ? section("player", `${player?.name ?? "Player"}'s own folder`, v.playerDir, v.playerFiles) : null,
    v.alsoLoaded.length ? h("div", { class: "panel", id: "mods-also" }, h("b", {}, "Also loaded by the layer"),
      h("p", { class: "muted small" }, "The layer reads these too, by itself. A name found in an earlier folder is skipped."),
      ...v.alsoLoaded.map((d) => h("div", { class: "row" }, h("span", { class: "small" }, d), h("span", { class: "spacer" }), btn("Open folder", () => api.open(d))))) : null,
    v.vise ? h("div", { class: "panel", id: "mods-vise" }, h("div", { class: "row" }, h("b", {}, "VISE"), h("span", { class: "spacer" }),
      h("label", { class: "check" }, h("input", { type: "checkbox", checked: v.vise === "on", onchange: (e: Event) => run(async () => { await api.modsSetVise(playerId, (e.target as HTMLInputElement).checked); await again(); }) }), h("span", {}, v.vise === "on" ? "On" : "Off"))),
      h("p", { class: "muted small" }, "Turned off by renaming its xinput1_4.dll to .off, as VODKA's own launcher does. Its plugins and scripts are managed in VISE's own folders.")) : null,
    ...v.notes.map((n) => h("div", { class: "warn", style: "margin:8px 0" }, `⚠ ${n}`)),
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn("Close", closeModal, "b primary")));
}

// ---------- DLSS 5 ----------
/** DLSS 5 (experimental): its own folder beside the layer, filled by Get-DLSS5.cmd or from files
 *  picked here; turned on per install or per player as the "dlss5" launch option. */
async function dlss5Dialog(playerId: string) {
  const v = await api.dlss5(playerId);
  const cur = S.players.find((c) => c.player.id === playerId);
  const again = () => dlss5Dialog(playerId);
  const st = v.status;
  const tier: Record<string, string> = { RTX50: "RTX 50", "RTX20-40": "RTX 20/30/40" };
  const setPlayer = async (val: string) => {
    if (!cur) return;
    const d = structuredClone(cur.player);
    d.options = { ...d.options };
    delete d.options.dlss5;
    if (val) d.options.reshade = val; else delete d.options.reshade;
    await api.updatePlayer(d);
    await refresh();
    await again();
  };
  const curProf = S.profiles.find((x) => x.id === (cur?.player.profile || S.config.defaultProfile));
  const ownPick = pickOf(cur?.player.options?.reshade, cur?.player.options?.dlss5);
  const playerSel = h("select", { id: "dlss5-player", onchange: (e: Event) => run(() => setPlayer((e.target as HTMLSelectElement).value)) },
    ...[["", `Profile's (${pickLabel(profilePick(curProf) || "off")})`], ...pickChoices()]
      .map(([val, l]) => h("option", { value: val, selected: val === ownPick }, l)));
  if (!v.supported) {
    modal(h("h2", {}, "DLSS 5"), h("p", {}, `${v.installName}'s layer doesn't load mods, and DLSS 5 comes in through ReShade as one.`), h("div", { class: "row" }, h("span", { class: "spacer" }), btn("Close", closeModal)));
    return;
  }
  const cmd = `scripts\\Get-DLSS5.cmd "${v.exeDir}"`;
  modal(h("h2", {}, "DLSS 5 (experimental)"),
    h("p", { class: "small" }, "DLSS 5 neural rendering through ReShade and RenoDX's DLSS 5 add-on, from its own folder beside the layer. While it's on, the layer takes DLSS from that folder and loads ReShade from its reshade folder; the normal dlss and streamline folders aren't touched, and turning it off puts everything back."),
    h("div", { class: "panel", id: "dlss5-files" },
      h("div", { class: "row" }, h("b", {}, st.ready ? "Ready" : st.exists ? "Incomplete" : "Not set up"), h("span", { class: "spacer" }), h("span", { class: "muted small" }, st.folder)),
      ...st.files.map((f) => h("div", { class: `small ${f.present ? "" : f.required ? "bad" : "muted"}`, "data-dlss5-file": f.name },
        `${f.present ? "✓" : f.required ? "✗" : "–"} ${f.name}: ${f.about}`)),
      st.model ? h("div", { class: "small", id: "dlss5-model" }, `Model: ${st.modelLabel}`) : null,
      st.model && v.gpuTier && st.model !== "other" && st.model !== v.gpuTier
        ? h("div", { class: "bad small" }, `This PC's card is ${tier[v.gpuTier]}; run ${cmd} ${v.gpuTier} to get its model.`) : null),
    h("h3", {}, "Get the files"),
    h("p", { class: "small" }, "Run this from the launcher's folder. It finds your card and gets NVIDIA DLSS 310.9.16, ReShade 6.8.0 (add-on build), RenoDX's DLSS 5 add-on 10.8.0 and the model for your card: NVIDIA's signed build for RTX 50, ShortFuse's patched build for RTX 20/30/40. Every download but ReShade's is checked by SHA-256."),
    h("pre", { class: "small", id: "dlss5-cmd" }, cmd),
    h("div", { class: "row" },
      btn("Add files I downloaded…", async () => {
        const files = await pickFiles(["dll", "addon64"]);
        if (!files.length) return;
        const r = await api.dlss5AddFiles(playerId, files);
        await again();
        return r;
      }, "b", { id: "dlss5-add" }),
      btn("Copy DLSS from the normal folder", async () => { const r = await api.dlss5CopyDlss(playerId); await again(); return r; }, "b", { title: v.dlssDir }),
      h("span", { class: "spacer" }),
      st.exists ? btn("Remove…", async () => { if (!(await ask(`Move ${st.folder} to _to_delete?`))) return; const r = await api.dlss5Remove(playerId); await again(); return r; }, "b danger") : null),
    h("h3", {}, "Turn it on"),
    field(`For ${cur?.player.name ?? "this player"}`, playerSel),
    h("div", { class: "row" }, h("span", { class: "muted small" }, "Keep this look apart from others: a ReShade profile, picked by a settings profile or on the Play panel."), h("span", { class: "spacer" }),
      btn("Save this ReShade setup as a profile…", async () => { const n = prompt("ReShade profile name", "DLSS 5"); if (!n) return; const v2 = await api.reshadeFromDlss5(playerId, n); closeModal(); settingsTarget = { kind: "reshade", id: v2.id }; view = "settings"; await refresh(); return `ReShade profile ${v2.name} made.`; }, "b", { id: "dlss5-save-reshade" })),
    h("p", { class: "muted small" }, `Off unless a settings profile or the player picks it (also on the Play panel), with the install's ReShade setup or a ReShade profile. Now ${v.onForPlayer === "on" ? "on" : "off"} for ${cur?.player.name ?? "this player"}.`),
    h("ul", { class: "small" },
      h("li", {}, "In the game, choose DLSS as the upscaler. ReShade's overlay opens with Home."),
      h("li", {}, "With the player's Mods set to None, DLSS 5 can't load: Play says so."),
      h("li", {}, "\"NR needs the Streamline setting\" in the first minute or two, before you're in the game, is the add-on not having seen a DLSS frame yet; it turns to Active once the game draws one. Leave EnableHooks as it is. A ReShade profile with a big shader pack starts slower: tick \"Load only the preset's effects\" on it."),
      h("li", {}, "Untested with this layer. If the game doesn't start or DLSS 5 doesn't show, turn it off.")),
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn("Close", closeModal, "b primary")));
}

// ---------- settings profiles: presets, imports, DLSS 5 and ReShade ----------
const KEY_LABELS: [string, string][] = [["upscaler", "upscaler"], ["upscaler_mode", "mode"], ["frame_rate", "fps cap"], ["frame_generation", "frame gen"], ["ray_reconstruction", "RR"], ["draw_scale", "draw"], ["texture_detail", "textures"]];
/** A short line of a settings file's main values. */
function keyValues(values: Record<string, string>): string {
  const parts = KEY_LABELS.filter(([k]) => values[k]).map(([k, l]) => `${l} ${values[k]}`);
  const rest = Object.keys(values).length - parts.length;
  return [...parts, rest > 0 ? `+${rest} more` : ""].filter(Boolean).join(" · ") || "all defaults";
}

/** DLSS 5 with ReShade, as one choice: "off", "install" (the install's ReShade setup) or a
 *  ReShade profile's id; "" = not chosen here. Older "dlss5" on/off counts as install/off. */
function pickOf(reshade: string | undefined, dlss5: string | undefined): string {
  if (reshade === "none") return "install";
  if (reshade) return reshade;
  return dlss5 === "on" ? "install" : dlss5 === "off" ? "off" : "";
}
function pickLabel(v: string): string {
  if (!v || v === "off") return "Off";
  if (v === "install") return "On, the install's ReShade setup";
  return `On: ${S.reshadeProfiles?.find((r) => r.id === v)?.name ?? `${v} (missing)`}`;
}
/** The choices of a DLSS 5 / ReShade select, after its first ("not chosen here") entry. */
const pickChoices = (): [string, string][] => [["off", "Off"], ["install", pickLabel("install")], ...(S.reshadeProfiles ?? []).map((r) => [r.id, pickLabel(r.id)] as [string, string])];
const profilePick = (p: Profile | undefined) => pickOf(p?.reshade, p?.options?.dlss5);

/** What a settings profile brings besides its settings.ini values. */
function profileBrings(p: Profile | undefined): string {
  if (!p) return "";
  const pick = profilePick(p);
  return pick && pick !== "off" ? `DLSS 5 ${pickLabel(pick)}` : "";
}

/** DLSS 5, ReShade profile and the other launch options a settings profile sets. */
function profileLinks(profile: Profile, inst: Install | undefined): HTMLElement {
  const kind = inst ? S.kindDefs?.[inst.kind] : undefined;
  const save = async (change: Partial<Profile>) => { await api.saveProfile({ ...profile, ...change }, false); await refresh(); };
  const setOpt = (key: string, v: string) => {
    const o = { ...(profile.options ?? {}) };
    if (v) o[key] = v; else delete o[key];
    return run(() => save({ options: o }));
  };
  const opts = kind?.launchOptions ?? [];
  const sel = (id: string, value: string, choices: [string, string][], onchange: (v: string) => unknown, title = "") =>
    h("select", { id, title, onchange: (e: Event) => onchange((e.target as HTMLSelectElement).value) }, ...choices.map(([v, l]) => h("option", { value: v, selected: v === value }, l)));
  const others = opts.filter((o) => o.key !== "dlss5");
  const consoleName: Record<string, string> = { "series-x": "Series X", "series-s": "Series S" };
  const setCount = others.filter((o) => profile.options?.[o.key]).length;
  return h("div", { class: "panel quick-host", id: "profile-links" },
    profile.about ? h("p", { class: "muted small", style: "margin-top:0" }, profile.about) : null,
    h("div", { class: "quick" },
      h("label", { class: "q" }, h("span", { class: "ql" }, "DLSS 5 / ReShade"),
        sel("pl-reshade", profilePick(profile) === "off" ? "" : profilePick(profile), [["", "Off (default)"], ...pickChoices().slice(1)], (v) => {
          const o = { ...(profile.options ?? {}) };
          delete o.dlss5;
          return run(() => save({ reshade: v, options: o }));
        }),
        h("span", { class: "muted small" }, "a player's own choice wins; the install's DLSS 5 setting isn't used")),
      h("label", { class: "q" }, h("span", { class: "ql" }, "Console"),
        sel("pl-console", profile.options?.console ?? "", [["", `Not set (the install's: ${consoleName[inst?.console ?? ""] ?? "layer default"})`], ["series-x", "Series X"], ["series-s", "Series S"]], (v) => setOpt("console", v)),
        h("span", { class: "muted small" }, "a player's own console wins"))),
    others.length ? fold("profile-launch-options", { class: "more-opts", id: "pl-more" },
      `Launch options${setCount ? ` (${setCount} set)` : ""}`,
      h("div", { class: "quick" }, ...others.map((o) => h("label", { class: "q" }, h("span", { class: "ql" }, o.label),
        sel(`pl-opt-${o.key}`, profile.options?.[o.key] ?? "", [["", "Not set (the install's)"], ...o.choices.map((c) => [c.value, c.label] as [string, string])], (v) => setOpt(o.key, v), o.about))))) : null,
    h("p", { class: "muted small", style: "margin-bottom:0" }, "Order at Play: the layer's default, then the install, then this profile, then the player's own choices."));
}

async function presetDialog() {
  const presets: Preset[] = await api.profilePresets();
  modal(h("h2", {}, "New profile from a preset"),
    h("p", { class: "small" }, "Starting points; each makes a new profile you can change. Values a layer version doesn't know are left alone by it."),
    ...presets.map((pr) => h("div", { class: "panel", "data-preset": pr.id },
      h("div", { class: "row" }, h("b", {}, pr.name), h("span", { class: "spacer" }),
        btn("Make this profile", async () => {
          const n = prompt("Profile name", pr.name);
          if (!n) return;
          const p = await api.profileFromPreset(pr.id, n);
          settingsTarget = { kind: "profile", id: p.id };
          closeModal();
          await refresh();
          return `Profile ${p.name} made.`;
        }, "b small")),
      h("div", { class: "small" }, pr.about),
      h("div", { class: "muted small" }, [keyValues(pr.values), pr.options.dlss5 ? `DLSS 5 ${pr.options.dlss5}` : ""].filter(Boolean).join(" · ")))),
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn("Close", closeModal)));
}

async function importIniDialog(extra?: string) {
  modal(h("h2", {}, "Import profiles from other installs"), h("p", { class: "muted" }, "Looking for settings.ini files…"));
  const found = await api.findSettingsFiles(extra);
  const picked = new Map<string, string>();
  const rows = found.map((f) => {
    const name = h("input", { value: f.folder.split(/[\\/]/).filter((x) => !/^(data|portable)$/i.test(x)).pop() ?? "Imported", oninput: () => { if (picked.has(f.path)) picked.set(f.path, name.value); } }) as HTMLInputElement;
    const tick = h("input", { type: "checkbox", onchange: (e: Event) => { if ((e.target as HTMLInputElement).checked) picked.set(f.path, name.value); else picked.delete(f.path); } });
    return h("tr", { "data-ini": f.path },
      h("td", {}, tick),
      h("td", { class: "small", title: f.path }, f.folder),
      h("td", { class: "small muted" }, f.modified ? new Date(f.modified * 1000).toLocaleDateString() : ""),
      h("td", { class: "small" }, keyValues(f.values)),
      h("td", {}, name));
  });
  modal(h("h2", {}, "Import profiles from other installs"),
    h("p", { class: "small" }, "The settings.ini files other installs and layers wrote, newest first. Tick the ones to make profiles from; nothing changes in those folders."),
    found.length
      ? h("table", { class: "tbl", id: "ini-table" }, h("tr", {}, h("th", {}), h("th", {}, "Folder"), h("th", {}, "Changed"), h("th", {}, "Values set"), h("th", {}, "Profile name")), ...rows)
      : h("p", { class: "muted" }, "None found here. Pick a folder to look in."),
    h("div", { class: "row" },
      btn("Look in another folder…", async () => { const f = await pickFolder(); if (f) await importIniDialog(f); }),
      h("span", { class: "spacer" }), btn("Cancel", closeModal),
      btn("Make profiles", async () => {
        if (!picked.size) return "Tick at least one.";
        for (const [path, name] of picked) await api.importProfile(name || "Imported", path);
        closeModal();
        await refresh();
        return `${picked.size} profile${picked.size === 1 ? "" : "s"} made.`;
      }, "b primary", { id: "ini-make" })));
}

function newReshadeDialog() {
  const cur = current();
  const name = h("input", { placeholder: "Name", value: "DLSS 5" }) as HTMLInputElement;
  const done = async (v: ReshadeProfile) => { settingsTarget = { kind: "reshade", id: v.id }; view = "settings"; closeModal(); await refresh(); return `ReShade profile ${v.name} made.`; };
  modal(h("h2", {}, "New ReShade profile"),
    h("p", { class: "small" }, "A ReShade setup of its own: ReShade.ini (with the DLSS 5 add-on's Strength and Style), presets, shaders and textures. Pick one for a settings profile or a player; DLSS 5 runs then use it. ReShade itself and the DLSS 5 files stay in the install's dlss5 folder."),
    field("Name", name),
    h("div", { class: "qcol", style: "gap:8px" },
      cur ? btn(`Copy the DLSS 5 setup ${cur.player.name} plays with now`, async () => done(await api.reshadeFromDlss5(cur.player.id, name.value)), "b", { id: "rs-from-dlss5" }) : null,
      btn("Import a ReShade folder (one with a ReShade.ini)…", async () => { const f = await pickFolder(); if (f) return done(await api.reshadeCreate(name.value, f)); }, "b"),
      btn("Import a zip (an exported profile or a ReShade setup)…", async () => { const f = await pickFile(undefined, ["zip"]); if (f) return done(await api.reshadeCreate(name.value, f)); }, "b"),
      btn("Start empty (the add-on's defaults)", async () => done(await api.reshadeCreate(name.value)), "b", { id: "rs-empty" })),
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn("Cancel", closeModal)));
  name.focus();
}

function reshadeEditor(el: HTMLElement, id: string) {
  const r = S.reshadeProfiles?.find((x) => x.id === id);
  if (!r) { el.append(h("p", { class: "muted" }, "Not found.")); return; }
  const usedBy = S.profiles.filter((p) => p.reshade === id).map((p) => p.name);
  const add = (what: string, ext?: string[]) => async () => {
    const files = await pickFiles(ext);
    if (!files.length) return;
    const m = await api.reshadeAdd(id, what, files);
    await refresh();
    return m;
  };
  const addFolder = (what: string) => async () => {
    const f = await pickFolder();
    if (!f) return;
    const m = await api.reshadeAdd(id, what, [f]);
    await refresh();
    return m;
  };
  const open = (rid: string, sub: string) => async () => api.open(await api.reshadeFolder(rid, sub));
  const style: Record<string, string> = { "0": "Model A", "1": "Model B" };
  el.append(h("div", { class: "row", style: "margin:10px 0" },
    h("h3", { style: "margin:0" }, `ReShade profile: ${r.name}`), h("span", { class: "spacer" }),
    btn("Rename", async () => { const n = prompt("Name", r.name); if (n) { await api.reshadeRename(id, n); await refresh(); } }),
    btn("Duplicate", async () => { const n = prompt("Name of the copy", `${r.name} copy`); if (n) { const c = await api.reshadeDuplicate(id, n); settingsTarget = { kind: "reshade", id: c.id }; await refresh(); } }, "b", { id: "rs-duplicate" }),
    btn("Export…", async () => { const to = await pickSave({ defaultPath: `${r.id}.zip`, filters: [{ name: "zip", extensions: ["zip"] }] }); if (to) { await api.reshadeExport(id, to); return `Saved ${to}`; } }),
    btn("Remove", async () => { if (await ask(`Move the ReShade profile ${r.name} to _to_delete?${usedBy.length ? ` ${usedBy.join(", ")} use it.` : ""}`)) { await api.reshadeRemove(id); settingsTarget = null; await refresh(); } }, "b danger")),
    h("p", { class: "muted small" }, r.about),
    h("div", { class: "panel", id: "rs-summary" },
      h("div", { class: "small" }, `DLSS 5 add-on: Strength ${r.strength || "default (1)"}, Style ${style[r.style] ?? (r.style || "default")}. Change them in the game (ReShade's overlay, Home), and they're kept here.`),
      h("div", { class: "small" }, `${r.shaders} shader file${r.shaders === 1 ? "" : "s"} · ${r.textures} texture${r.textures === 1 ? "" : "s"} · used by ${usedBy.length ? usedBy.join(", ") : "no settings profile yet"}`),
      h("div", { class: "muted small" }, r.dir)),
    h("h3", {}, "Preset"),
    h("div", { class: "row" },
      r.presets.length
        ? h("select", { id: "rs-preset", onchange: (e: Event) => run(async () => { await api.reshadeSetPreset(id, (e.target as HTMLSelectElement).value); await refresh(); }) },
          ...(r.presets.includes(r.preset) ? [] : [h("option", { value: "", selected: true }, r.preset || "none yet")]),
          ...r.presets.map((p) => h("option", { value: p, selected: p === r.preset }, p)))
        : h("span", { class: "muted small" }, "None yet: ReShade makes ReShadePreset.ini when you turn an effect on in the game."),
      btn("Import a preset…", add("preset", ["ini"]))),
    h("label", { class: "check", style: "margin-top:8px" },
      h("input", { type: "checkbox", id: "rs-fast", checked: r.fastStart, onchange: (e: Event) => run(async () => { await api.reshadeSetFastStart(id, (e.target as HTMLInputElement).checked); await refresh(); }) }),
      h("span", {}, "Load only the preset's effects (faster start)")),
    h("p", { class: "muted small" }, "With a big shader pack, ReShade compiling every effect at each start can take a minute or more. Until the game draws its first DLSS frame, the DLSS 5 add-on shows \"NR needs the Streamline setting\"; that goes away by itself once you're in the game. Off: every effect is loaded, so any can be turned on in the overlay without a reload."),
    h("h3", {}, "Shaders and textures"),
    h("p", { class: "small" }, "Third-party shaders (.fx, .fxh) and the textures they load. Add files, a folder, or a shader pack's zip: its Shaders and Textures folders go where they belong. They're this profile's alone: no other profile sees them. A file already there goes to _to_delete first."),
    h("div", { class: "row" },
      btn("Add shaders…", add("shaders", ["fx", "fxh", "zip"]), "b", { id: "rs-add-shaders" }),
      btn("Add a shader folder…", addFolder("shaders")),
      btn("Add textures…", add("textures")),
      btn("Open folder", open(id, ""), "b", { id: "rs-open" }),
      btn("Shaders", open(id, "shaders"), "b small"),
      btn("Textures", open(id, "textures"), "b small")),
    h("h3", {}, "Add-ons"),
    h("p", { class: "small" }, "ReShade add-ons (.addon64) this profile loads, such as a DLSS 5 feed or texture-loading add-on. At the profile's first DLSS 5 run, the add-ons beside ReShade in the install (the DLSS 5 add-on among them) are copied in once, as a fresh install has them (marked \"from the install\"). After that they're this profile's own: runs never replace them. Untick one to leave it out. Texture mods that are game mods (.dll, .asi) go under Mods."),
    h("div", { id: "rs-addons" }, ...(r.addons.length ? r.addons.map((a) => h("label", { class: "check", "data-addon": a.name },
      h("input", { type: "checkbox", checked: a.on, onchange: (e: Event) => run(async () => { await api.reshadeSetAddon(id, a.name, (e.target as HTMLInputElement).checked); await refresh(); }) }),
      h("span", {}, a.name), a.managed ? h("span", { class: "muted small" }, " from the install") : null))
      : [h("p", { class: "muted small" }, "None yet. The install's add-ons (the DLSS 5 add-on among them) are copied in at this profile's first DLSS 5 run.")])),
    h("div", { class: "row" },
      btn("Add add-ons…", add("addons", ["addon64", "addon", "zip"]), "b", { id: "rs-add-addons" }),
      btn("Open add-ons folder", open(id, "addons"), "b small")));
}

// ---------- tools ----------
function viewTools(m: HTMLElement) {
  const cur = current();
  const inst = installOf(cur?.player);
  const kind = inst ? S.kindDefs?.[inst.kind] : undefined;
  m.append(h("h2", {}, "Tools"), h("p", { class: "muted" }, `Install: ${inst?.name ?? "none"} · Player: ${cur?.player.name ?? "none"}. One layer process at a time; nothing while the game runs.`));
  const go = (t: string) => () => startRun(() => api.tool(t, cur?.player.id));
  const dis = !!S.running || !inst || !cur;
  const modes = Object.keys(kind?.prepareModes ?? {});
  const MODE: Record<string, [string, string]> = {
    full: ["Full", "every shader and its pipelines (--pipelines): slowest, smoothest first play"],
    balanced: ["Balanced", "shaders, and the pipelines that are cheap to make (needs a layer that knows --prepare-mode)"],
    fast: ["Fast", "shaders only; pipelines are made while playing"],
  };
  m.append(h("div", { class: "panel" },
    h("div", { class: "row" }, btn("Warm / preload pipelines", go("preload"), "b", { disabled: dis }), h("span", { class: "muted small" }, "larp exits by itself; VODKA is closed 60 s after its completion line.")),
    kind?.translate ? h("div", { class: "row", style: "margin-top:8px", id: "prepare" }, h("span", {}, "Prepare shaders:"),
      ...(modes.length ? modes : ["full"]).map((md) => btn(MODE[md]?.[0] ?? md, go(modes.length ? `translate:${md}` : "translate"), "b", { disabled: dis, title: MODE[md]?.[1] ?? "" })),
      h("span", { class: "muted small" }, "Full is what every version knows; the end shows how many were cached, translated and skipped.")) : null,
    h("div", { class: "row", style: "margin-top:8px" }, btn("Show active paths", go("config"), "b", { disabled: dis }),
      btn("Mods…", () => cur && modsDialog(cur.player.id), "b", { disabled: !cur || !kind?.mods }),
      btn("DLSS 5…", () => cur && dlss5Dialog(cur.player.id), "b", { disabled: !cur || !kind?.mods, id: "open-dlss5" })),
    h("div", { class: "row", style: "margin-top:8px" },
      btn("Open data folder", () => cur && api.open(cur.dataDir), "b", { disabled: !cur }),
      btn("Open cache folder", () => inst && api.open(inst.cacheDir), "b", { disabled: !inst }),
      btn("Open launcher logs", () => api.open(`${S.root}\\logs`)))));

  // PC checks, each on its own or all together.
  const checks = h("div", { id: "checks" });
  const drawChecks = () => checks.replaceChildren(...checkInfos.map((c) => {
    const r = checkResults[c.id];
    return h("div", { class: "checkline", "data-check-line": c.id },
      r ? checkRow(r, inst?.id, drawChecks) : h("div", { class: "row" }, h("span", { class: "muted" }, "·"), h("b", {}, c.title), c.admin ? h("span", { class: "badge" }, "admin") : null, h("span", { class: "spacer" })),
      h("div", { class: "row" }, h("span", { class: "muted small", style: "flex:1" }, c.about),
        btn("Run", async () => {
          const res = await api.checks([c.id], inst?.id);
          if (res[0]) checkResults[c.id] = res[0];
          else return `${c.title}: nothing to check on this PC.`;
          drawChecks();
        }, "b", { "data-run": c.id })));
  }));
  m.append(h("h3", {}, "PC checks"), h("div", { class: "panel" },
    h("div", { class: "row" }, h("span", { class: "muted small", style: "flex:1" }, "The usual causes of crashes and low frame rates. Choose which run before Play under Options & paths."),
      btn("Run all", async () => {
        checks.replaceChildren(h("div", { class: "spinner" }));
        const res = await api.checks([], inst?.id);
        for (const c of res) checkResults[c.id] = c;
        drawChecks();
      }, "b primary", { id: "run-all-checks" })), checks));
  if (checkInfos.length) drawChecks();
  else void api.checkList().then((l) => { checkInfos = l; drawChecks(); });

  // Install files.
  const files = h("div", { id: "files" }, filesResult && inst && filesResult.installName === inst.name ? fileRows(filesResult, exeFolder(inst)) : null);
  m.append(h("h3", {}, "Install files"), h("div", { class: "panel" },
    h("div", { class: "row" }, h("span", { class: "muted small", style: "flex:1" }, "The game files, the shader-replace folder, and the Agility SDK, DLSS, Streamline, FSR, XeSS and SDL3 files beside the layer, checked by SHA-256."),
      btn("Check install files", async () => {
        files.replaceChildren(h("div", { class: "spinner" }));
        filesResult = await api.installFiles(inst?.id);
        files.replaceChildren(fileRows(filesResult, exeFolder(inst!)));
      }, "b primary", { disabled: !inst, id: "check-files" })), files));
}

// ---------- troubleshooting ----------
function viewTrouble(m: HTMLElement) {
  m.append(h("h2", {}, "Troubleshooting"));
  const q = h("input", { placeholder: "Search code, text…" }) as HTMLInputElement;
  const list = h("div");
  m.append(q, list);
  void api.errorDb().then((db) => {
    const draw = () => list.replaceChildren(...db.entries.filter((e) => !q.value || JSON.stringify(e).toLowerCase().includes(q.value.toLowerCase())).map(errorPanel));
    q.oninput = draw;
    draw();
  });
}
function errorPanel(e: { title: string; codes: (number | string)[]; causes: string[]; steps: string[]; source: string }) {
  return h("div", { class: "panel" }, h("h3", { style: "margin-top:0" }, e.title), h("div", { class: "muted small" }, e.codes.join(" / ")),
    ...e.causes.map((c) => h("p", {}, c)), h("ol", {}, ...e.steps.map((s) => h("li", {}, s))),
    h("div", { class: "muted small" }, `Source: ${e.source}. Bundle logs and run them through sanitize-evidence.ps1 before posting.`));
}

// ---------- running ----------
function viewRunning(m: HTMLElement) {
  const r = S.running;
  if (!r && lastRun) {
    m.append(h("h2", {}, "Last run"), endedPanel(lastRun), h("pre", { class: "log" }, logLines.slice(-400).join("\n")));
    return;
  }
  if (!r) {
    m.append(h("p", { class: "muted" }, "Nothing running."));
    return;
  }
  m.append(h("h2", {}, `${r.mode}: ${r.installName}`),
    h("p", { class: "muted small" }, r.command),
    runPanel());
  if (liveOn || r.mode !== "play") m.append(h("pre", { class: "log", id: "log" }, logLines.slice(-400).join("\n")));
  setTimeout(() => {
    const el = document.getElementById("log");
    if (el) el.scrollTop = el.scrollHeight;
  });
}

/** The progress box alone, so a progress update redraws it and not the log. */
function runPanel() {
  const r = S.running!;
  const p = progress;
  const total = p?.total ?? p?.queued ?? null;
  const left = p?.left ?? (p?.total != null && p.done != null ? p.total - p.done : null);
  const frac = total && left !== null && !p?.complete ? Math.max(0, Math.min(1, 1 - left / total)) : null;
  const liveSwitch = r.mode === "play" && !readingLog
    ? h("label", { class: "check", title: "Off: the game's lines aren't read while it runs (less CPU); the log file is still written and read when it exits." },
      h("input", { type: "checkbox", id: "live-log", checked: liveOn, onchange: (e: Event) => run(() => setLive((e.target as HTMLInputElement).checked, true)) }),
      h("span", {}, "Live log"))
    : null;
  if ((idle && !liveOn) || readingLog) {
    return h("div", { class: "panel", id: "runpanel" },
      h("div", { class: "row" }, h("span", {}, readingLog ? "The game has exited. Reading the session log…" : "Minimized while playing: the launcher is idle until the game exits."),
        h("span", { class: "spacer" }), liveSwitch,
        readingLog ? null : btn("Stop", async () => { await api.stop(false); return "Asked the game to close."; }),
        readingLog ? null : btn("Force stop", async () => { if (await ask("Terminate the layer now?")) await api.stop(true); }, "b danger")),
      readingLog ? h("div", { class: "spinner" }) : h("p", { class: "muted small" }, "No log or progress is shown while you play; restore this window or tick Live log to see them. Saves, backups and errors are handled when it ends."));
  }
  const fps = S.config.showFps !== false && p?.fps ? h("span", { class: "fps", id: "fps" }, `${p.fps.toFixed(0)} FPS · ${p.frameMs?.toFixed(1) ?? "?"} ms`) : null;
  return h("div", { class: "panel", id: "runpanel" },
    h("div", { class: "row" }, h("span", { id: "elapsed" }, `Elapsed ${elapsedText()}`), fps,
      p?.complete ? h("span", { class: "ok" }, r.mode === "play" ? "· pipelines loaded" : "· all queued pipelines made")
        : left !== null ? h("span", {}, `· ${left} pipelines left`) : null,
      !p?.complete && p?.rate ? h("span", { class: "muted" }, `· ${p.rate.toFixed(0)}/min`) : null,
      !p?.complete && p?.etaSecs ? h("span", {}, `· ETA ${mins(p.etaSecs)}`) : null,
      h("span", { class: "spacer" }), liveSwitch,
      btn("Stop", async () => { await api.stop(false); return "Asked the game to close. If it is still running in 45 s, use Force stop."; }),
      btn("Force stop", async () => { if (await ask("Terminate the layer now? Work already finished stays in the cache.")) await api.stop(true); }, "b danger")),
    frac !== null ? h("div", { class: "bar", style: "margin-top:8px" }, h("div", { style: `width:${(frac * 100).toFixed(1)}%` })) : null,
    r.mode === "play" && !liveOn ? h("p", { class: "muted small", id: "live-off" }, "Live log off: the game's lines aren't read while it runs, so the log, progress and FPS here are paused. The log file is still written, and saves, errors and the session's FPS are read when the game exits.") : null,
    r.mode !== "play" ? h("p", { class: "muted small" }, "The first minutes are slow (the largest compute and ray-tracing pipelines come first), so an early ETA is pessimistic. Do not use the game window a warm-up opens.") : null);
}

/** Elapsed time counted here from the last update, so the back end needn't send one every second. */
let progressAt = 0;
function elapsedText() {
  const base = progress?.elapsedSecs ?? 0;
  const s = base + (progress ? Math.floor((Date.now() - progressAt) / 1000) : 0);
  return s >= 3600 ? mins(s) : `${Math.floor(s / 60)} min`;
}
setInterval(() => {
  if (view !== "running" || !S?.running || document.hidden || idle) return;
  const el = document.getElementById("elapsed");
  const t = `Elapsed ${elapsedText()}`;
  if (el && el.textContent !== t) el.textContent = t;
}, 10000);

function endedPanel(e: RunEnded) {
  const player = S.players.find((c) => c.player.id === e.playerId)?.player;
  const panel = h("div", {},
    h("div", { class: "panel" }, h("p", {}, e.summary), e.shaderSummary ? h("p", { id: "shader-summary" }, e.shaderSummary) : null,
      ...(e.notes ?? []).map((n) => h("p", { class: "warn small" }, `⚠ ${n}`)),
      h("p", { class: "muted small" }, `Exit code ${e.code ?? "?"}${e.code != null && e.code < 0 ? ` (0x${(e.code >>> 0).toString(16).toUpperCase()})` : ""}`), btn("Open log", () => api.open(e.log))),
    ...e.errors.map(errorPanel),
    e.crash ? h("div", { class: "panel", id: "crash" }, h("h3", { style: "margin-top:0" }, "The layer's crash record"), h("pre", { class: "log small" }, e.crash),
      h("p", { class: "muted small" }, "From crashes.log in the player's data folder. Include it when reporting the crash.")) : null);
  if (e.settingsChanges.length && player) {
    const box = h("div", { class: "panel" }, h("h3", { style: "margin-top:0" }, "Settings changed in game"));
    for (const c of e.settingsChanges) {
      const row = h("div", { class: "row" }, h("b", {}, c.key), h("span", { class: "muted" }, `${c.before ?? "(none)"} → ${c.after ?? "(none)"}`), h("span", { class: "spacer" }));
      const done = (label: string) => row.replaceChildren(h("span", { class: "ok" }, `${c.key}: ${label}`));
      row.append(
        btn("Keep for this player", async () => { await api.resolveSetting(player.id, c.key, c.after, "keep"); done("kept for the player"); }),
        btn("Save to profile", async () => { await api.resolveSetting(player.id, c.key, c.after, "profile"); done("saved to the profile"); }),
        btn("Discard", async () => { await api.resolveSetting(player.id, c.key, c.after, "discard"); done("discarded"); }));
      box.append(row);
    }
    panel.append(box);
  }
  return panel;
}

// ---------- events ----------
void listen<string>("run-line", (ev) => {
  logLines.push(ev.payload);
  if (logLines.length > 4000) logLines.splice(0, 1000);
  const el = document.getElementById("log");
  if (el) {
    // Append, don't rebuild: the text would otherwise be copied whole on every line.
    const atEnd = el.scrollHeight - el.scrollTop - el.clientHeight < 40;
    el.append((el.firstChild ? "\n" : "") + ev.payload);
    if (el.childNodes.length > 1200) {
      el.textContent = logLines.slice(-400).join("\n");
    }
    if (atEnd) el.scrollTop = el.scrollHeight;
  }
});
/** A minimized game's log file, read while the live log is on: the newest lines of each read. */
void listen<string[]>("run-lines", (ev) => {
  logLines.push(...ev.payload);
  if (logLines.length > 4000) logLines.splice(0, logLines.length - 3000);
  const el = document.getElementById("log");
  if (el) {
    const atEnd = el.scrollHeight - el.scrollTop - el.clientHeight < 40;
    el.textContent = logLines.slice(-400).join("\n");
    if (atEnd) el.scrollTop = el.scrollHeight;
  }
});
void listen<boolean>("run-live", (ev) => {
  if (liveOn === ev.payload) return;
  liveOn = ev.payload;
  if (view === "running" && S?.running) render();
});
void listen<boolean>("run-idle", (ev) => {
  idle = ev.payload;
  readingLog = !ev.payload;
  if (ev.payload) { liveOn = false; liveOffByHand = false; idleSince = Date.now(); }
  const panel = document.getElementById("runpanel");
  if (view === "running" && S?.running && panel) panel.replaceWith(runPanel());
});
void listen<Progress>("run-progress", (ev) => {
  progress = ev.payload;
  progressAt = Date.now();
  const panel = document.getElementById("runpanel");
  if (view === "running" && S?.running && panel) panel.replaceWith(runPanel());
});
void listen<RunEnded>("run-ended", async (ev) => {
  lastRun = ev.payload;
  progress = null;
  idle = false;
  readingLog = false;
  await refresh();
  if (lastRun.mode === "play" || lastRun.errors.length || lastRun.settingsChanges.length) {
    view = "running";
    render();
  }
  toast(lastRun.summary, (lastRun.code ?? 0) !== 0);
});

document.addEventListener("keydown", (e) => { if (e.key === "Escape") closeModal(); });

void refresh().catch((e) => toast(String(e), true));

// Coming back to the window refreshes the player cards (another PC may have synced), but never
// a screen with a form on it: that would throw away what was typed or picked.
window.addEventListener("focus", () => {
  if (picking || view !== "players" || document.querySelector(".modal-bg")) return;
  void run(refresh);
});
