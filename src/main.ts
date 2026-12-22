import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open as pick, save as pickSave } from "@tauri-apps/plugin-dialog";
import { api, checked, Perf, AppView, Check, CheckInfo, ConsoleProfile, Detected, FileResult, Found, FoundFlag, GlobalVar, GpuSummary, Install, InstallFiles, InstallView, KeyInfo, Kind, LaunchOption, LayerPage, ModFile, PortableRequest, PreloadMode, PrepareJob, PrepareStatus, QualityPreset, Player, PlayerCard, Preset, Profile, Progress, ReshadeProfile, RunEnded, Schema, SyncStatus } from "./api";
import { t as tr } from "./i18n";
import * as libs from "./libraries";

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
const copyOf = (name: string) => tr("ui.common.copy_of", { name });
const pct = (p: number | null | undefined) => (p === null || p === undefined ? "?" : `${p.toFixed(1)} %`);
const mins = (s: number) => (s >= 3600 ? tr("ui.mins.h_min", { v0: Math.floor(s / 3600), v1: Math.floor((s % 3600) / 60) }) : tr("ui.mins.min_s", { v0: Math.floor(s / 60), v1: s % 60 }));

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

/** What to do when a script started from here ends, by its file name. */
const scriptDone: Record<string, (() => unknown)[]> = {};

/**
 * The one way Vice Deck runs a download script: shows the exact script, command and folder, says
 * it will reach the internet, and runs it only on Run. `after` runs when the script's window closes.
 */
async function runScript(file: string, args: string[] = [], after?: () => unknown) {
  const p = await api.scriptPlan(file, args);
  const ok = await new Promise<boolean>((resolve) => {
    const done = (v: boolean) => { hideDialog(bg); resolve(v); };
    const go = btn(tr("ui.script.run"), () => done(true), "b primary", { id: "script-run" });
    const bg = h("div", { class: "modal-bg ask", id: "script-dialog", onclick: (e: Event) => { if (e.target === bg) done(false); } },
      h("div", { class: "modal", ...DIALOG, onkeydown: (e: KeyboardEvent) => { if (e.key === "Escape") { e.stopPropagation(); done(false); } } },
        h("h2", {}, tr("ui.script.title", { file: p.file })),
        h("p", { class: "warn", id: "script-internet" }, tr("ui.script.internet")),
        h("div", { class: "muted small" }, tr("ui.script.script")), h("pre", { class: "small", id: "script-path" }, p.script),
        h("div", { class: "muted small" }, tr("ui.script.command")), h("pre", { class: "small", id: "script-command" }, p.command),
        h("div", { class: "muted small" }, tr("ui.script.folder")), h("pre", { class: "small" }, p.dir),
        h("p", { class: "muted small" }, tr("ui.script.window")),
        h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.ask.cancel"), () => done(false), "b", { id: "script-cancel" }), go)));
    showDialog(bg);
    go.focus();
  });
  if (!ok) return;
  const r = await api.runScript(p.file, args);
  if (after) (scriptDone[p.file] ??= []).push(after);
  return r;
}

/** Yes/no in the launcher's own style; stacks above an open dialog without closing it. */
function ask(text: string, yes = tr("ui.ask.ok")): Promise<boolean> {
  return new Promise((resolve) => {
    const done = (v: boolean) => { hideDialog(bg); resolve(v); };
    const ok = btn(yes, () => done(true), "b primary");
    const bg = h("div", { class: "modal-bg ask", onclick: (e: Event) => { if (e.target === bg) done(false); } },
      h("div", { class: "modal small-modal", ...DIALOG, onkeydown: (e: KeyboardEvent) => { if (e.key === "Escape") { e.stopPropagation(); done(false); } } },
        h("p", {}, text), h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.ask.cancel"), () => done(false)), ok)));
    showDialog(bg);
    ok.focus();
  });
}

/** Asks for a line of text in the launcher's own style; null = cancelled. Stacks above an open dialog. */
function askText(text: string, value = "", yes = tr("ui.ask.ok")): Promise<string | null> {
  return new Promise((resolve) => {
    const done = (v: string | null) => { hideDialog(bg); resolve(v); };
    const input = h("input", { value, "aria-label": text, style: "width:100%", onkeydown: (e: KeyboardEvent) => { if (e.key === "Enter") { e.preventDefault(); done(input.value); } } }) as HTMLInputElement;
    const bg = h("div", { class: "modal-bg ask", id: "ask-text", onclick: (e: Event) => { if (e.target === bg) done(null); } },
      h("div", { class: "modal small-modal", ...DIALOG, onkeydown: (e: KeyboardEvent) => { if (e.key === "Escape") { e.stopPropagation(); done(null); } } },
        h("p", {}, text), input, h("div", { class: "row", style: "margin-top:12px" }, h("span", { class: "spacer" }), btn(tr("ui.ask.cancel"), () => done(null)), btn(yes, () => done(input.value), "b primary"))));
    showDialog(bg);
    input.focus();
    input.select();
  });
}

const DIALOG = { role: "dialog", "aria-modal": "true", tabindex: "-1" };
/** What had the keyboard before each open dialog, to give it back. */
const focusBefore = new WeakMap<Element, Element | null>();
/** Only the dialog on top takes the mouse and the keyboard. */
function topDialog() {
  const open = [...document.querySelectorAll<HTMLElement>(".modal-bg")].sort((a, b) => Number(a.classList.contains("ask")) - Number(b.classList.contains("ask")));
  for (const el of [document.getElementById("app")!, ...open]) el.inert = open.length > 0 && el !== open[open.length - 1];
}
function showDialog(bg: HTMLElement) {
  focusBefore.set(bg, document.activeElement);
  document.body.append(bg);
  topDialog();
  bg.querySelector<HTMLElement>(".modal")?.focus({ preventScroll: true });
}
function hideDialog(bg: Element | null) {
  if (!bg) return;
  const was = focusBefore.get(bg) as HTMLElement | null | undefined;
  bg.remove();
  topDialog();
  // The page may have been drawn again since: the same button is found by its id.
  (was?.isConnected ? was : was?.id ? document.getElementById(was.id) : null)?.focus({ preventScroll: true });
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
function pathInput(value: string, onchange: (v: string) => void, file = false, ext?: string[], live = false): [HTMLElement, HTMLElement] {
  const i = h("input", { value, onchange: () => onchange(i.value), ...(live ? { oninput: () => onchange(i.value) } : {}) }) as HTMLInputElement;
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
  const bg = h("div", { class: "modal-bg", onclick: (e: Event) => { if (e.target === bg) closeModal(); } }, h("div", { class: "modal", ...DIALOG }, ...kids));
  showDialog(bg);
}
function closeModal() {
  hideDialog(document.querySelector(".modal-bg:not(.ask)"));
}

// ---------- forms ----------
/** What each form holds, by name. An edited form keeps its values through any redraw (another
 *  panel's Save, a change elsewhere, coming back to the window) until it is saved. */
const forms = new Map<string, { base: string; d: object }>();
function form<T extends object>(name: string, fresh: T): T {
  const f = forms.get(name);
  if (f && JSON.stringify(f.d) !== f.base) return f.d as T;
  const d = structuredClone(fresh);
  forms.set(name, { base: JSON.stringify(fresh), d });
  return d;
}
const formSaved = (name: string) => forms.delete(name);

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
    h("h1", {}, tr("ui.app.name")), S.version ? h("div", { class: "muted small", id: "version", style: "margin:-6px 0 8px" }, tr("ui.app.version", { v: S.version })) : null,
    navItem("players", tr("ui.render.play")), navItem("settings", tr("ui.render.settings")), navItem("installs", tr("ui.render.installs")),
    navItem("paths", tr("ui.render.options_paths")), navItem("tools", tr("ui.render.tools")), navItem("trouble", tr("ui.render.troubleshooting")),
    S.running || lastRun || S.job ? h("button", { class: `run ${view === "running" ? "on" : ""}`, onclick: () => { view = "running"; render(); } }, activeJob() ? tr("ui.prepare.running_short") : S.running ? tr("ui.render.running", { mode: tr(`ui.mode.${S.running.mode}`) }) : tr("ui.render.last_run")) : null,
  );
  const main = h("main", { "data-view": view });
  const views: Record<View, (m: HTMLElement) => void> = { players: viewPlayers, settings: viewSettings, installs: viewInstalls, paths: viewPaths, tools: viewTools, trouble: viewTrouble, running: viewRunning };
  views[view](main);
  // The keyboard stays where it was when the page is drawn again, and typing goes on at the cursor.
  const at = document.activeElement as HTMLInputElement | HTMLTextAreaElement | null;
  const typing = at?.id && at.closest("main") ? { id: at.id, from: /^(INPUT|TEXTAREA)$/.test(at.tagName) ? at.selectionStart : null, to: at.selectionEnd } : null;
  app.replaceChildren(nav, main);
  const back = typing ? (document.getElementById(typing.id) as HTMLInputElement | null) : null;
  if (back && typing) {
    back.focus({ preventScroll: true });
    if (typing.from !== null) back.setSelectionRange(typing.from, typing.to);
  }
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
  m.append(h("div", { class: "row" }, h("h2", {}, tr("ui.players.play")), h("span", { class: "spacer" }),
    S.config.installs.length ? h("span", { class: "muted" }, tr("ui.players.default_install")) : null,
    S.config.installs.length
      ? h("select", { onchange: (e: Event) => run(async () => { await api.setDefaultInstall((e.target as HTMLSelectElement).value); await refresh(); }) },
        ...S.config.installs.map((i) => h("option", { value: i.id, selected: i.id === S.config.defaultInstall }, i.name)))
      : btn(tr("ui.players.add_an_install"), () => { view = "installs"; editingInstall = blankInstall(); render(); })));
  const cards = h("div", { class: "cards" });
  for (const c of S.players) {
    const p = c.player;
    cards.append(h("div", { class: `card ${p.id === S.config.currentPlayer ? "on" : ""}`, onclick: () => run(async () => { await api.selectPlayer(p.id); await refresh(); }) },
      h("button", { class: "name", id: `pick-${p.id}`, "aria-pressed": p.id === S.config.currentPlayer ? "true" : "false" }, h("span", { class: "dot", style: `background:${p.color}` }), p.name, p.locked ? h("span", { class: "badge" }, tr("ui.badge.locked")) : null),
      c.sync ? h("div", { class: `sync s-${c.sync.state}`, title: c.sync.detail }, syncLabel(c.sync)) : null,
      h("div", { class: "meta" }, c.saves ? `${pct(c.percent)} · ${c.chapter ?? ""}` : tr("ui.players.no_saves_yet"), h("br"), c.mission ?? "", h("br"), p.lastPlayed ? tr("ui.players.played", { v0: p.lastPlayed.replace("T", " ").slice(0, 16) }) : ""),
      h("div", { class: "icons", onclick: (e: Event) => e.stopPropagation() },
        btn(tr("ui.players.saves"), () => openArchive(p.id), "b", { title: tr("ui.players.live_slots_every_archived_save_and") }),
        btn(tr("ui.players.settings"), () => { settingsTarget = { kind: "player", id: p.id }; view = "settings"; render(); }, "b", { title: tr("ui.players.this_player_s_settings_overrides") }),
        btn("⋯", () => editPlayer(p), "b more", { title: tr("ui.players.edit_player"), "aria-label": tr("ui.players.edit_player") }))));
  }
  cards.append(h("button", { class: "card add", title: tr("ui.players.new_player"), "aria-label": tr("ui.players.new_player"), onclick: () => newPlayer() }, "+"));
  const steps = gettingStarted();
  if (steps) m.append(steps);
  m.append(cards);
  if (!cur) {
    m.append(h("p", { class: "muted" }, S.players.length ? tr("ui.players.pick_a_player") : tr("ui.players.make_a_player_with_then_import")));
    return;
  }
  const p = cur.player;
  const inst = installOf(p);
  const overrides = Object.keys(p.overrides).length;
  const warn: string[] = [];
  if (!S.config.installs.length) warn.push(tr("ui.players.no_layer_yet"));
  if (!S.gameExeFound) warn.push(tr("ui.players.game_folder_missing"));
  if (S.runningLayers.length && !S.running) warn.push(tr("ui.players.running_outside", { names: S.runningLayers.join(", ") }));
  m.append(playPanel(cur, inst, warn, overrides));
}

const LARP_FOLDER_ABOUT = tr("ui.common.after_each_session_copy_this_player");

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
  const consoleName: Record<string, string> = { ...consoleProfileNames(), "series-x": tr("ui.playPanel.series_x"), "series-s": tr("ui.playPanel.series_s") };
  const ver = layerVersion(inst?.id);
  const effValues = { ...(prof?.values ?? {}), ...p.overrides };
  const cNote = consoleNote(inst?.kind, ver, p.console || prof?.options?.console || inst?.console || "", effValues);
  const items: HTMLElement[] = [
    quick(tr("ui.playPanel.install"), sel("q-install", p.install, [["", tr("ui.playPanel.default", { v0: defInst?.name ?? tr("ui.common.none") })], ...S.config.installs.map((i) => [i.id, i.name] as [string, string])], (v) => save({ install: v }))),
    quick(tr("ui.playPanel.profile"), sel("q-profile", p.profile, [["", tr("ui.playPanel.default", { v0: S.profiles.find((x) => x.id === S.config.defaultProfile)?.name ?? tr("ui.common.none") })], ...S.profiles.map((x) => [x.id, x.name] as [string, string])], (v) => save({ profile: v })),
      [brings, tr("ui.playPanel.setting_override", { overrides: overrides })].filter(Boolean).join(" · ")),
    quick(tr("ui.playPanel.console"), sel("q-console", p.console, [["", prof?.options?.console ? tr("ui.playPanel.profile_s", { v0: consoleName[prof.options.console] ?? prof.options.console }) : tr("ui.playPanel.the_install_s", { v0: consoleName[inst?.console ?? ""] ?? tr("ui.playPanel.layer_default") })], ["series-x", tr("ui.playPanel.series_x")], ["series-s", tr("ui.playPanel.series_s")]], (v) => save({ console: v })), cNote || undefined),
  ];
  const presets = presetsFor(inst?.id);
  if (presets.length) {
    items.push(quick(tr("ui.quality.presets"), qualityRow(presets, effValues, p.overrides, `player.${p.id}`, (next) => save({ overrides: next })),
      tr("ui.quality.for_player", { name: p.name })));
  }
  if (kind?.mods) {
    items.push(quick(tr("ui.playPanel.mods"), h("span", { class: "qrow" },
      sel("q-mods", p.mods, [["", tr("ui.playPanel.install_s_mods_folder")], ...(kind.mods.dirEnv ? [["player", tr("ui.playPanel.own_folder_then_the_install_s")] as [string, string]] : []), ["off", tr("ui.playPanel.none")]], (v) => save({ mods: v })),
      btn(tr("ui.playPanel.manage"), () => modsDialog(p.id), "b small"))));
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
    items.push(quick(tr("ui.playPanel.dlss_5_reshade"), h("span", { class: "qrow" },
      sel("q-reshade", own, [["", tr("ui.playPanel.profile_s", { v0: pickLabel(fromProf) })], ...pickChoices()], setPick, dlss.about),
      btn(ready ? tr("ui.playPanel.files") : tr("ui.playPanel.set_up"), () => dlss5Dialog(p.id), "b small"),
      rsId ? btn(tr("ui.playPanel.edit"), () => { settingsTarget = { kind: "reshade", id: rsId }; view = "settings"; render(); }, "b small") : null),
      ready ? (on ? tr("ui.playPanel.off_by_default_this_player_s") : "") : h("span", { class: on ? "bad" : "muted small" },
        tr("ui.playPanel.dlss_5", { v0: iv?.dlss5 === "incomplete" ? tr("ui.playPanel.files_incomplete") : tr("ui.playPanel.not_set_up"), v1: on ? tr("ui.playPanel.play_will_refuse_until_it_is") : "" }))));
  }
  if (!dlss && inst && (pickOf(p.options.reshade, p.options.dlss5) || profilePick(prof) || "off") !== "off") {
    items.push(quick(tr("ui.playPanel.dlss_5_reshade"), h("span", { class: "muted small", id: "q-no-dlss5" }, tr("ui.playPanel.dlss_5_not_for_layer", { name: inst.name }))));
  }
  items.push(quick(tr("ui.playPanel.larp_s_own_save_folder"), h("label", { class: "check", id: "q-larp" },
    h("input", { type: "checkbox", checked: !!p.syncLarpFolder, onchange: (e: Event) => run(() => save({ syncLarpFolder: (e.target as HTMLInputElement).checked })) }),
    h("span", {}, tr("ui.playPanel.keep_in_step_with_this_player"))), h("span", { title: LARP_FOLDER_ABOUT }, tr("ui.playPanel.after_each_session_the_old_copy"))));
  if (S.config.syncFolder && !p.syncId) {
    items.push(quick(tr("ui.playPanel.sync_between_pcs"), h("span", { class: "qrow" },
      btn(tr("ui.playPanel.share_to_the_sync_folder"), () => shareFlow(p), "b small primary", { id: "q-share" })),
      h("span", { class: "bad" }, tr("ui.playPanel.not_shared_yet_nothing_of_this"))));
  } else if (!S.config.syncFolder) {
    items.push(quick(tr("ui.playPanel.sync_between_pcs"), h("span", { class: "muted small" }, tr("ui.playPanel.sync_off")), h("span", {}, tr("ui.playPanel.set_a_sync_folder_under_options"))));
  }
  const rest = opts.filter((o) => o.key !== "dlss5");
  const above = (k: string) => prof?.options?.[k] ? [tr("ui.playPanel.profile_s_2"), prof.options[k]] as const : [tr("ui.playPanel.install_s"), inst?.options?.[k]] as const;
  const changed = rest.filter((o) => p.options[o.key]).length;
  const launcherOpt = (key: "showFps" | "minimizeWhilePlaying", on: boolean) => run(async () => {
    await api.saveLauncherOptions({ showFps: S.config.showFps ?? true, minimizeWhilePlaying: S.config.minimizeWhilePlaying ?? false, checksBeforePlay: { ...(S.config.checksBeforePlay ?? {}) }, [key]: on });
    await refresh();
  });
  items.push(quick(tr("ui.playPanel.while_playing"), h("span", { class: "qcol" },
    h("label", { class: "check" }, h("input", { type: "checkbox", id: "q-fps", checked: S.config.showFps ?? true, onchange: (e: Event) => launcherOpt("showFps", (e.target as HTMLInputElement).checked) }), h("span", {}, tr("ui.playPanel.show_fps_and_frame_time"))),
    h("label", { class: "check" }, h("input", { type: "checkbox", id: "q-minimize", checked: S.config.minimizeWhilePlaying ?? false, onchange: (e: Event) => launcherOpt("minimizeWhilePlaying", (e.target as HTMLInputElement).checked) }), h("span", {}, tr("ui.playPanel.minimize_the_launcher")))),
    h("span", {}, tr("ui.playPanel.for_every_player_also_under_options"))));
  const optRow = (o: LaunchOption) => quick(o.label,
    optControl(o, p.options[o.key] ?? "", `${above(o.key)[0]} (${choiceLabel(o, above(o.key)[1]) ?? above(o.key)[1] ?? tr("ui.playPanel.layer_default")})`, kind?.label ?? "", ver, (v) => setOpt(o.key, v), `q-opt-${o.key}`));
  // The layer's extra environment lines and command line, here too (they are the layer's).
  const extra = inst ? (() => {
    const name = `extra:${inst.id}`;
    const d = form(name, { env: inst.extraEnv.join("\n"), args: joinArgs(inst.args) });
    const env = h("textarea", { id: "q-extra-env", rows: 3, placeholder: "LARP_RT=HARDWARE", oninput: () => (d.env = env.value) }, d.env) as HTMLTextAreaElement;
    const args = h("input", { id: "q-extra-args", value: d.args, placeholder: "--stream-budget 6000", oninput: () => (d.args = args.value) }) as HTMLInputElement;
    return h("div", { id: "q-extra" }, h("h4", {}, tr("ui.playPanel.extra_title", { name: inst.name })),
      h("p", { class: "muted small" }, tr("ui.playPanel.extra_about")),
      field(tr("ui.installForm.extra_environment_name_value_per_line"), env), field(tr("ui.layer.args"), args),
      h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.launcherOptions.save"), async () => {
        await api.saveInstall({ ...inst, extraEnv: d.env.split(/\r?\n/), args: [d.args] }, false);
        formSaved(name);
        await refresh();
        return tr("ui.layer.saved", { name: inst.name });
      }, "b primary", { id: "q-extra-save" })));
  })() : null;
  const more = rest.length || extra ? fold("play-launch-options", { class: "more-opts", id: "q-more" },
    tr("ui.playPanel.launch_options", { v0: changed ? tr("ui.playPanel.set_for", { changed: changed, name: p.name }) : "" }),
    h("div", { class: "quick" }, ...groupedOptions(rest, optRow, "play", (kids) => h("div", { class: "quick" }, ...kids))), extra) : null;
  let prepared: PrepareStatus | null = null;
  const vram = h("p", { class: "small", id: "q-vram" });
  void api.vramLastRun(p.id).then((r) => {
    if (!r) return;
    const v = { peak: (r.peakUsedMb / 1024).toFixed(1), budget: (r.medianBudgetMb / 1024).toFixed(1) };
    vram.replaceChildren(r.pressure ? tr("ui.vram.last_run_pressure", v) : tr("ui.vram.last_run", v));
  }).catch(() => undefined);
  return h("div", { class: "panel play" },
    h("div", { class: "row" },
      h("h3", { style: "margin:0" }, `${p.name}`),
      h("span", { class: "muted small" }, inst ? tr("ui.playPanel.data", { name: inst.name, dataDir: cur.dataDir }) : ""),
      h("span", { class: "spacer" }),
      btn(tr("ui.playPanel.back_up_now"), async () => { const r = await api.backupNow(p.id); await refresh(); return r; }, "b", { disabled: !!S.running }),
      btn(tr("ui.prepare.prepare"), () => inst && prepareDialog(p, inst, prepared), "b", { disabled: !!S.running || !!activeJob() || !inst, id: "prepare-open" }),
      btn(tr("ui.playPanel.play_as", { name: p.name }), () => playFlow(cur), "b primary", { disabled: !!S.running || !!activeJob() || !inst })),
    prepareStatusLine(p, inst ?? null, (s) => { prepared = s; }),
    warn.length ? h("div", { class: "warn", style: "margin:10px 0" }, ...warn.map((w) => h("div", {}, `⚠ ${w}`))) : null,
    h("div", { class: "quick" }, ...items),
    more,
    cur.sync ? syncPanel(cur) : null,
    vram,
    p.lastSummary ? h("p", { class: "small" }, tr("ui.playPanel.last_run", { lastSummary: p.lastSummary })) : null);
}

/** The first steps, shown on Play until each is done. */
function gettingStarted(): HTMLElement | null {
  const go = (v: View) => () => { view = v; render(); };
  const steps: [boolean, string, string, () => unknown][] = [
    [S.gameExeFound, tr("ui.gettingStarted.choose_the_game_folder"), tr("ui.gettingStarted.options_paths"), go("paths")],
    [S.config.installs.length > 0, tr("ui.gettingStarted.add_a_layer_install_vodka_or"), tr("ui.gettingStarted.installs"), go("installs")],
    [S.players.length > 0, tr("ui.gettingStarted.make_a_player_for_your_playthrough"), tr("ui.gettingStarted.new_player"), () => newPlayer()],
    [S.players.some((c) => c.saves > 0), tr("ui.gettingStarted.bring_in_saves_you_already_have"), tr("ui.gettingStarted.options_paths"), go("paths")],
    [checked("pc") && checked("layer"), tr("ui.gettingStarted.perform_checks"), tr("ui.gettingStarted.tools"), go("tools")],
  ];
  if ([0, 1, 2, 4].every((i) => steps[i][0])) return null;
  return h("div", { class: "panel getting-started", id: "getting-started" },
    h("h3", { style: "margin:0 0 6px" }, tr("ui.gettingStarted.getting_started")),
    h("p", { class: "muted small" }, tr("ui.gettingStarted.then_select_the_player_and_press")),
    ...steps.map(([done, label, button, act], i) => h("div", { class: `row step ${done ? "done" : ""}` },
      h("span", { class: "n" }, done ? "✓" : String(i + 1)), h("span", {}, label), h("span", { class: "spacer" }),
      done ? null : btn(button, act, i === steps.findIndex(([d]) => !d) ? "b primary" : "b"))));
}

function newPlayer() {
  const create = async () => { const p = await api.createPlayer(i.value); await api.selectPlayer(p.id); closeModal(); await refresh(); };
  const i = h("input", { placeholder: tr("ui.newPlayer.name"), onkeydown: (e: KeyboardEvent) => { if (e.key === "Enter") void run(create); if (e.key === "Escape") closeModal(); } }) as HTMLInputElement;
  modal(h("h2", {}, tr("ui.newPlayer.new_player")), field(tr("ui.newPlayer.name"), i),
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.newPlayer.cancel"), closeModal), btn(tr("ui.newPlayer.create"), create, "b primary")));
  i.focus();
}

/** One select per launch option of a kind. `values` is changed in place; "" removes the key. */
function optionFields(kind: string, values: Record<string, string>, defaultLabel: (o: LaunchOption) => string, version: string | null = null): HTMLElement[] {
  const k = S.kindDefs?.[kind];
  if (!k?.launchOptions?.length) return [];
  // DLSS 5 is chosen with its ReShade setup on the Play panel and in settings profiles.
  const row = (o: LaunchOption) => field(o.label, optControl(o, values[o.key] ?? "", defaultLabel(o), k.label, version, (v) => { if (v) values[o.key] = v; else delete values[o.key]; }),
    h("span", { class: "muted small" }, o.about));
  return groupedOptions(k.launchOptions.filter((o) => o.key !== "dlss5"), row, `form-${kind}`, (kids) => h("div", {}, ...kids));
}
const choiceLabel = (o: LaunchOption, v: string | undefined) => o.choices.find((c) => c.value === v)?.label;

/** The main graphics card, read once in the background (null when it can't be read). */
let gpu: GpuSummary | null = null;
void api.gpuSummary().then((g) => { gpu = g; if (S && g) render(); }).catch(() => undefined);

const verOf = (s?: string | null) => (s ?? "").match(/(\d+)\.(\d+)\.(\d+)/)?.slice(1).map(Number) ?? null;
/** Whether a layer of `version` has what came in `since`; an unknown version counts as having it. */
function hasSince(since: string | undefined, version: string | null | undefined): boolean {
  const s = verOf(since), v = verOf(version);
  if (!s || !v) return true;
  for (let i = 0; i < 3; i++) if (v[i] !== s[i]) return v[i] > s[i];
  return true;
}
const layerVersion = (installId?: string | null) => S.installs.find((x) => x.install.id === installId)?.caps?.version ?? null;

/** What changing this option costs (a slower next start, shaders translated again), or "". */
function optionWarning(o: LaunchOption): string {
  return [o.identity ? tr("ui.opt.identity_warning") : "", o.retranslates ? tr("ui.opt.retranslates_warning") : ""].filter(Boolean).join(" ");
}

const CUSTOM = "__custom__";
/** A launch option's control: its choices, a value of one's own where the option takes one, and
 *  greyed (not passed) on a layer older than the option. `onchange` gets "" for "not set here". */
function optControl(o: LaunchOption, value: string, first: string, kindLabel: string, version: string | null, onchange: (v: string) => unknown, id?: string): HTMLElement {
  const ok = hasSince(o.since, version);
  const own = !!o.custom && !!value && !o.choices.some((c) => c.value === value);
  const c = o.custom;
  const commit = (v: string) => {
    if (c?.kind === "int" && v) {
      const n = Number(v);
      if (!Number.isInteger(n) || (c.min !== null && c.min !== undefined && n < c.min) || (c.max !== null && c.max !== undefined && n > c.max)) {
        toast(tr("ui.opt.out_of_range", { min: c.min ?? "", max: c.max ?? "", unit: c.unit }), true);
        return;
      }
    }
    const w = optionWarning(o);
    void run(async () => { await onchange(v); if (w) toast(w); });
  };
  const input = c ? h("input", {
    type: c.kind === "int" ? "number" : "text", value: own ? value : "", class: "opt-own", "data-own": o.key,
    placeholder: c.kind === "int" ? tr("ui.opt.range", { min: c.min ?? "", max: c.max ?? "", unit: c.unit }) : tr("ui.opt.own_value"),
    style: own || (!o.choices.length && value) || !o.choices.length ? "" : "display:none",
    onchange: () => commit((input as HTMLInputElement).value.trim()),
  }) as HTMLInputElement : null;
  if (input && c?.kind === "int") { if (c.min !== null && c.min !== undefined) input.min = String(c.min); if (c.max !== null && c.max !== undefined) input.max = String(c.max); }
  const sel = h("select", { id, title: o.about, "data-option": o.key, onchange: () => {
    if (sel.value === CUSTOM) { if (input) { input.style.display = ""; input.focus(); } return; }
    if (input) input.style.display = "none";
    commit(sel.value);
  } },
    h("option", { value: "" }, first),
    ...o.choices.map((ch) => h("option", { value: ch.value, selected: ch.value === value }, ch.label)),
    c && o.choices.length ? h("option", { value: CUSTOM, selected: own }, tr("ui.opt.custom")) : null) as HTMLSelectElement;
  if (!ok) { sel.disabled = true; if (input) input.disabled = true; }
  return h("span", { class: "qrow" }, o.choices.length || !c ? sel : null, input,
    !ok ? h("span", { class: "muted small" }, tr("ui.opt.needs_version", { label: kindLabel, since: o.since ?? "" })) : null);
}

/** Launch options in their groups: the main list, then Advanced / experimental and Shader fixes, folded shut. */
function groupedOptions(opts: LaunchOption[], row: (o: LaunchOption) => HTMLElement, foldName: string, wrap: (kids: HTMLElement[]) => HTMLElement): HTMLElement[] {
  const main = opts.filter((o) => !o.group);
  const adv = opts.filter((o) => o.group === "advanced");
  const fixes = opts.filter((o) => o.group === "shaderFixes");
  const out = main.map(row);
  if (adv.length) out.push(fold(`${foldName}-advanced`, { class: "more-opts sub", "data-group": "advanced" }, tr("ui.opt.advanced"), wrap(adv.map(row))));
  if (fixes.length) out.push(fold(`${foldName}-fixes`, { class: "more-opts sub", "data-group": "shaderFixes" }, tr("ui.opt.shader_fixes"),
    h("p", { class: "muted small" }, tr("ui.opt.shader_fixes_about")), wrap(fixes.map(row))));
  return out;
}

const lowVram = (cp: ConsoleProfile) => !!gpu && gpu.vramGib > 0 && gpu.vramGib < cp.minVramGiB;
/** Every kind's console profile names, for a console value saved before PS5 Pro became a preset. */
const consoleProfileNames = (): Record<string, string> => Object.fromEntries(Object.values(S.kindDefs ?? {}).flatMap((k) => (k.consoleProfiles ?? []).map((cp) => [cp.id, cp.label])));

/** A note on the console value: one saved as PS5 Pro (now a quality preset) starts with the layer's
 *  own console, and says so. */
function consoleNote(_kindId: string | undefined, _version: string | null, value: string, _values: Record<string, string>): string {
  const name = consoleProfileNames()[value];
  return name ? tr("ui.console.now_a_preset", { label: name }) : "";
}

/** The settings keys each layer's settings list has (loaded once per layer), so a preset made for
 *  another layer sets only keys this one reads. */
const schemaKeys: Record<string, Set<string> | null> = {};
async function loadSchemaKeys(installId: string | undefined) {
  if (!installId || installId in schemaKeys) return;
  schemaKeys[installId] = null;
  const sc = await api.schema(installId).catch(() => null);
  if (sc) { schemaKeys[installId] = new Set(sc.keys.map((k) => k.key)); render(); }
}

/** The quality presets for a layer: its kind's own (Max FPS … Quality), else another kind's, then
 *  PS5 Pro (its kind's own list, else another's). They only set settings.ini values, so every layer
 *  can use them: keys the layer's settings list doesn't have are left out, and a preset with none
 *  left is not offered. */
function presetsFor(installId: string | undefined): QualityPreset[] {
  const inst = S.config.installs.find((i) => i.id === installId);
  const kinds = Object.values(S.kindDefs ?? {});
  const kind = inst ? S.kindDefs?.[inst.kind] : undefined;
  const ownBase = !!kind?.qualityPresets?.length, ownCp = !!kind?.consoleProfiles?.length;
  const base = ownBase ? kind!.qualityPresets! : kinds.find((k) => k.qualityPresets?.length)?.qualityPresets ?? [];
  const cps = ownCp ? kind!.consoleProfiles! : kinds.find((k) => k.consoleProfiles?.length)?.consoleProfiles ?? [];
  const fromConsole: QualityPreset[] = cps.map((cp) => ({ id: cp.id, label: lowVram(cp) ? tr("ui.console.low_vram_label", { label: cp.label }) : cp.label, about: cp.about, settings: cp.settings, settingsNvidia: cp.settingsNvidia, settingsOther: {} }));
  // A layer's own presets are made for it; ones borrowed from another kind keep only its keys.
  void loadSchemaKeys(installId);
  const keys = installId ? schemaKeys[installId] : null;
  const only = (m: Record<string, string>) => (keys ? Object.fromEntries(Object.entries(m).filter(([k]) => keys.has(k))) : m);
  const fit = (pr: QualityPreset) => ({ ...pr, settings: only(pr.settings), settingsNvidia: only(pr.settingsNvidia), settingsOther: only(pr.settingsOther) });
  return [...base.map((pr) => (ownBase ? pr : fit(pr))), ...fromConsole.map((pr) => (ownCp ? pr : fit(pr)))]
    .filter((pr) => Object.keys(pr.settings).length + Object.keys(pr.settingsNvidia).length > 0);
}

/** Quality presets (Max FPS … Quality) for a player's own settings or a profile's. Pressing the
 *  preset in effect again unsets it: the keys it wrote get back the values they had before
 *  (kept per player/profile under `undoKey`), or are removed when there is no such record. */
function qualityRow(presets: QualityPreset[], effective: Record<string, string>, current: Record<string, string>, undoKey: string, write: (next: Record<string, string>) => Promise<unknown>): HTMLElement {
  const nvidia = gpu?.vendor === "nvidia";
  const settingsOf = (pr: QualityPreset) => ({ ...pr.settings, ...(nvidia ? pr.settingsNvidia : pr.settingsOther) });
  const key = `vd.undo.${undoKey}`;
  const undo = (() => { try { return JSON.parse(localStorage.getItem(key) ?? "null") as { id?: string; label: string; prev: Record<string, string | null> } | null; } catch { return null; } })();
  const matches = (pr: QualityPreset) => Object.entries(settingsOf(pr)).every(([k, v]) => k === "frame_generation" || k === "frame_generator" || (effective[k] ?? "default") === v);
  const unset = async (pr: QualityPreset) => {
    const next = { ...current };
    const prev = undo && (undo.id ?? undo.label) === (undo.id ? pr.id : pr.label) ? undo.prev : null;
    for (const k of Object.keys(settingsOf(pr))) {
      const v = prev ? prev[k] ?? null : null;
      if (v === null) delete next[k]; else next[k] = v;
    }
    localStorage.removeItem(key);
    await write(next);
    return tr("ui.quality.undone", { label: pr.label });
  };
  const apply = async (pr: QualityPreset) => {
    const set = settingsOf(pr);
    // A preset over another keeps the values from before the first one, so unsetting goes all the way back.
    const base = undo?.prev ?? {};
    const prev = Object.fromEntries(Object.keys(set).map((k) => [k, k in base ? base[k] : current[k] ?? null]));
    localStorage.setItem(key, JSON.stringify({ id: pr.id, label: pr.label, prev }));
    await write({ ...current, ...set });
    return tr("ui.quality.applied", { label: pr.label });
  };
  return h("span", { class: "qrow wrap", "data-quality": undoKey },
    ...presets.map((pr) => {
      const on = matches(pr);
      return btn(pr.label, () => (on ? unset(pr) : apply(pr)), on ? "b small primary" : "b small",
        { title: on ? tr("ui.quality.press_again_to_unset", { about: pr.about }) : pr.about, "data-preset": pr.id, "aria-pressed": on ? "true" : "false" });
    }));
}

function editPlayer(p: Player) {
  const d = { ...p, options: { ...(p.options ?? {}) }, mods: p.mods ?? "" };
  const pInst = S.config.installs.find((i) => i.id === (d.install || S.config.defaultInstall));
  const kindDef = pInst ? S.kindDefs?.[pInst.kind] : undefined;
  const name = h("input", { value: d.name, oninput: (e: Event) => (d.name = (e.target as HTMLInputElement).value) });
  const color = h("input", { type: "color", value: d.color, oninput: (e: Event) => (d.color = (e.target as HTMLInputElement).value) });
  const install = h("select", { onchange: (e: Event) => (d.install = (e.target as HTMLSelectElement).value) },
    h("option", { value: "" }, tr("ui.editPlayer.default_install")), ...S.config.installs.map((i) => h("option", { value: i.id, selected: i.id === d.install }, i.name)));
  const consoleSel = h("select", { onchange: (e: Event) => (d.console = (e.target as HTMLSelectElement).value) },
    ...[["", tr("ui.editPlayer.the_install_s")], ["series-x", tr("ui.editPlayer.series_x")], ["series-s", tr("ui.editPlayer.series_s")]].map(([v, l]) => h("option", { value: v, selected: v === d.console }, l)));
  const locked = h("input", { type: "checkbox", checked: d.locked, onchange: (e: Event) => (d.locked = (e.target as HTMLInputElement).checked) });
  const toSm = h("input", { type: "checkbox", checked: d.copyToSaveManager, onchange: (e: Event) => (d.copyToSaveManager = (e.target as HTMLInputElement).checked) });
  const toLarp = h("input", { type: "checkbox", checked: d.syncLarpFolder, onchange: (e: Event) => (d.syncLarpFolder = (e.target as HTMLInputElement).checked) });
  const confirmBox = h("input", { placeholder: tr("ui.editPlayer.type_the_name_to_delete"), style: "flex:1;min-width:220px" }) as HTMLInputElement;
  const modsSel = h("select", { onchange: (e: Event) => (d.mods = (e.target as HTMLSelectElement).value) },
    ...[["", tr("ui.editPlayer.the_install_s_mods_folder")], ...(kindDef?.mods?.dirEnv ? [["player", tr("ui.editPlayer.this_player_s_own_folder_then")]] : []), ["off", tr("ui.editPlayer.none_no_mods")]]
      .map(([v, l]) => h("option", { value: v, selected: v === d.mods }, l)));
  const opts = pInst ? optionFields(pInst.kind, d.options, (o) => tr("ui.editPlayer.the_install_s_2", { v0: choiceLabel(o, pInst.options?.[o.key]) ?? pInst.options?.[o.key] ?? tr("ui.editPlayer.layer_default") }), layerVersion(pInst.id)) : [];
  modal(h("h2", {}, tr("ui.editPlayer.player", { name: p.name })), field(tr("ui.editPlayer.name"), name), field(tr("ui.editPlayer.colour"), color), field(tr("ui.editPlayer.install"), install), field(tr("ui.editPlayer.console"), consoleSel), field(tr("ui.editPlayer.locked"), h("span", { class: "check" }, locked, h("span", { class: "muted small" }, tr("ui.editPlayer.restores_need_the_player_s_name")))),
    field(tr("ui.editPlayer.save_manager"), h("span", { class: "check" }, toSm, h("span", { class: "muted small" },
      S.config.saveManagerDir ? tr("ui.editPlayer.also_copy_this_player_s_saves", { saveManagerDir: S.config.saveManagerDir }) : tr("ui.editPlayer.set_the_save_manager_folder_under")))),
    field(tr("ui.editPlayer.larp_s_own_folder"), h("span", { class: "check" }, toLarp, h("span", { class: "muted small" }, LARP_FOLDER_ABOUT))),
    opts.length ? h("h3", {}, tr("ui.editPlayer.launch_options")) : null,
    opts.length ? h("p", { class: "muted small" }, tr("ui.editPlayer.each_starts_at_the_install_s", { name: pInst!.name })) : null,
    ...opts,
    kindDef?.mods ? field(tr("ui.editPlayer.mods"), modsSel, btn(tr("ui.editPlayer.manage"), () => modsDialog(p.id))) : null,
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.editPlayer.cancel"), closeModal), btn(tr("ui.editPlayer.save"), async () => { const r = await api.updatePlayer(d); closeModal(); await refresh(); return r || undefined; }, "b primary")),
    ...syncSection(p),
    h("h3", {}, tr("ui.editPlayer.delete")), h("p", { class: "muted small" }, tr("ui.editPlayer.moves_the_player_s_folder_saves")),
    h("div", { class: "row" }, confirmBox, btn(tr("ui.editPlayer.delete_player"), async () => { const r = await api.deletePlayer(p.id, confirmBox.value); closeModal(); await refresh(); return tr("ui.editPlayer.moved_to", { r: r }); }, "b danger")));
}

// ---------- sync ----------
const SYNC_LABEL: Record<string, string> = {
  inSync: tr("ui.common.in_sync"), ahead: tr("ui.common.saves_to_send"), newer: tr("ui.common.newer_saves"), pushPending: tr("ui.common.send_pending"),
  staleOwnLock: tr("ui.common.lock_left_on_this_pc"), lockedOther: tr("ui.common.playing_elsewhere"), playingHere: tr("ui.common.playing_here"),
  waiting: tr("ui.common.saves_arriving"), conflict: tr("ui.common.conflict"), unreachable: tr("ui.common.folder_unreachable"),
};
function syncLabel(s: SyncStatus) {
  return s.state === "lockedOther" && s.lockMachine ? tr("ui.syncLabel.playing_on", { lockMachine: s.lockMachine }) : SYNC_LABEL[s.state] ?? s.state;
}
const when = (t: string) => (t ? new Date(t).toLocaleString([], { weekday: "short", month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" }) : "");

/** Play: a synced player checks the folder and takes the lock first (up to ~20 s). */
/** The checks turned on for before Play; true to go on. A failed check asks "Play anyway?". */
async function preflight(p: Player): Promise<boolean> {
  modal(h("h2", {}, tr("ui.preflight.checking_your_pc")), h("p", { class: "muted" }, tr("ui.preflight.the_checks_turned_on_under_options")), h("div", { class: "spinner" }));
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
    modal(h("h2", {}, tr("ui.preflight.before_you_play")), ...bad.map((c) => checkRow(c, installOf(p)?.id)),
      h("p", { class: "muted small" }, tr("ui.preflight.fix_it_here_or_under_tools")),
      h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.preflight.cancel"), () => done(false)), btn(tr("ui.preflight.play_anyway"), () => done(true), "b primary")));
  });
}

async function playFlow(c: PlayerCard) {
  const p = c.player;
  if (!(await preflight(p))) return;
  if (!p.syncId) return startRun(() => api.play(p.id));
  modal(h("h2", {}, tr("ui.playFlow.starting", { name: p.name })), h("p", {}, tr("ui.playFlow.checking_the_sync_folder_and_taking")), h("div", { class: "spinner" }));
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
    s.state === "conflict" || s.state === "lockedOther" || s.state === "unreachable" ? btn(tr("ui.syncPanel.details"), () => syncDialog(p, s)) : null,
    btn(tr("ui.syncPanel.sync_now"), () => syncNowFlow(p), "b", { disabled: !!S.running }),
    btn(tr("ui.syncPanel.history"), () => syncHistory(p)));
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
  const retry = btn(tr("ui.syncDialog.retry"), () => { closeModal(); const c = S.players.find((x) => x.player.id === p.id); if (c) return playFlow(c); });
  const later = btn(tr("ui.syncDialog.decide_later"), closeModal);
  if (s.state === "conflict") {
    const names = [...new Set(s.sides.flatMap((x) => x.slots.map((y) => y.name)))].sort();
    const head = h("tr", {}, h("th", {}, tr("ui.syncDialog.slot")), ...s.sides.map((x) => h("th", {}, x.thisPc && x.id === "local" ? tr("ui.syncDialog.this_pc", { machine: x.machine }) : `${x.machine}${x.created ? ` · ${when(x.created)}` : ""}`)));
    const rows = names.map((n) => h("tr", {}, h("td", {}, n), ...s.sides.map((x) => {
      const y = x.slots.find((z) => z.name === n);
      const differs = new Set(s.sides.map((o) => o.slots.find((z) => z.name === n)?.hash ?? "")).size > 1;
      return h("td", { class: differs ? "differs" : "" }, y ? `${y.title ?? "?"} · ${pct(y.percent)}` : h("span", { class: "muted" }, "—"));
    })));
    const furthest = h("tr", {}, h("td", {}, h("b", {}, tr("ui.syncDialog.furthest_save"))), ...s.sides.map((x) => h("td", {}, h("b", {}, pct(x.furthest)))));
    modal(h("h2", {}, tr("ui.syncDialog.choose_which_saves_to_keep", { name: p.name })),
      h("p", {}, tr("ui.syncDialog.both_this_pc_and_another_pc")),
      h("table", { class: "conflict" }, h("thead", {}, head), h("tbody", {}, ...rows, furthest)),
      h("div", { class: "row" }, h("span", { class: "spacer" }), later,
        ...s.sides.map((x) => btn(tr("ui.syncDialog.keep_saves", { v0: x.suggested ? "★ " : "", v1: x.id === "local" ? tr("ui.syncDialog.this_pc_s") : tr("ui.syncDialog.machine_s", { machine: x.machine }) }), async () => {
          const r = await api.syncResolve(p.id, x.id); closeModal(); await refresh(); return r;
        }, x.suggested ? "b primary" : "b"))),
      h("p", { class: "muted small" }, tr("ui.syncDialog.marks_the_side_with_the_furthest")));
    return;
  }
  if (s.state === "lockedOther") {
    const confirmBox = h("input", { placeholder: tr("ui.syncDialog.type_the_player_s_name"), style: "flex:1;min-width:220px" }) as HTMLInputElement;
    modal(h("h2", {}, tr("ui.syncDialog.is_in_use", { name: p.name })), h("p", {}, s.detail),
      h("p", { class: "muted" }, tr("ui.syncDialog.only_one_pc_can_play_a")),
      h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.syncDialog.close"), closeModal), retry),
      h("h3", {}, tr("ui.syncDialog.force_unlock")),
      h("p", { class: "muted small" }, tr("ui.syncDialog.only_if_crashed_or_lost_its", { v0: s.lockMachine || tr("ui.syncDialog.the_other_pc") })),
      h("div", { class: "row" }, confirmBox, btn(tr("ui.syncDialog.force_unlock"), async () => { const r = await api.syncForceUnlock(p.id, confirmBox.value); closeModal(); await refresh(); return r; }, "b danger")));
    return;
  }
  if (s.state === "unreachable") {
    modal(h("h2", {}, tr("ui.syncDialog.sync_folder_unreachable")), h("p", {}, s.detail),
      h("p", { class: "muted" }, tr("ui.syncDialog.a_synced_player_can_t_start")),
      h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.syncDialog.close"), closeModal),
        btn(tr("ui.syncDialog.stop_syncing_this_player"), async () => { if (!await ask(tr("ui.syncDialog.stop_syncing_on_this_pc_its", { name: p.name }))) return; await api.syncStop(p.id); closeModal(); await refresh(); return tr("ui.syncDialog.sync_stopped_for_this_player"); }), retry));
    return;
  }
  modal(h("h2", {}, s.state === "waiting" ? tr("ui.syncDialog.saves_still_arriving") : tr("ui.syncDialog.can_t_start_yet")), h("p", {}, s.detail),
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.syncDialog.close"), closeModal), retry));
}

async function syncHistory(p: Player) {
  const items = await api.syncHistory(p.id);
  const kind: Record<string, string> = { session: tr("ui.syncHistory.session"), share: tr("ui.syncHistory.shared"), resolve: tr("ui.syncHistory.conflict_resolved"), "sync-now": tr("ui.syncHistory.sync_now") };
  modal(h("div", { class: "modal-head" }, h("h2", {}, tr("ui.syncHistory.sync_history", { name: p.name })), h("span", { class: "spacer" }), btn(tr("ui.syncHistory.close"), closeModal)),
    items.length
      ? h("table", { class: "hist" },
        h("thead", {}, h("tr", {}, h("th", {}, tr("ui.syncHistory.when")), h("th", {}, tr("ui.syncHistory.pc")), h("th", {}, tr("ui.syncHistory.what")), h("th", {}, tr("ui.syncHistory.session")), h("th", {}, tr("ui.syncHistory.furthest")))),
        h("tbody", {}, ...items.map((i) => h("tr", { class: i.isBase ? "base" : "" },
          h("td", {}, when(i.manifest.created), i.isBase ? h("span", { class: "badge" }, tr("ui.syncHistory.this_pc_s_saves")) : null),
          h("td", {}, i.manifest.machine, i.thisPc ? h("span", { class: "muted" }, tr("ui.syncHistory.this_pc")) : null),
          h("td", {}, kind[i.manifest.kind] ?? i.manifest.kind, h("div", { class: "muted small" }, i.manifest.summary)),
          h("td", {}, i.manifest.sessionStart ? `${when(i.manifest.sessionStart)} → ${i.manifest.sessionEnd ? new Date(i.manifest.sessionEnd).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }) : "?"}` : ""),
          h("td", {}, pct(i.manifest.furthest))))))
      : h("p", { class: "muted" }, tr("ui.syncHistory.nothing_in_the_sync_folder_yet")));
}

async function shareFlow(p: Player) {
  await api.syncShare(p.id);
  closeModal();
  await refresh();
  return tr("ui.shareFlow.is_now_in_the_sync_folder", { name: p.name });
}

function syncSection(p: Player): HTMLElement[] {
  if (!S.config.syncFolder) return [h("h3", {}, tr("ui.syncSection.sync")), h("p", { class: "muted small" }, tr("ui.syncSection.sync_is_off_choose_a_sync"))];
  if (!p.syncId) return [h("h3", {}, tr("ui.syncSection.sync")), h("p", { class: "muted small" }, tr("ui.syncSection.shares_only_this_player_s_game")),
    h("div", { class: "row" }, btn(tr("ui.syncSection.share_this_player"), () => shareFlow(p), "b primary"))];
  return [h("h3", {}, tr("ui.syncSection.sync")), h("p", { class: "muted small" }, tr("ui.syncSection.synced_as", { syncId: p.syncId })),
    h("div", { class: "row" },
      btn(tr("ui.syncSection.sync_now"), () => { closeModal(); return syncNowFlow(p); }),
      btn(tr("ui.syncSection.history"), () => syncHistory(p)),
      btn(tr("ui.syncSection.stop_syncing"), async () => { if (!await ask(tr("ui.syncSection.stop_syncing_on_this_pc_its", { name: p.name }))) return; await api.syncStop(p.id); closeModal(); await refresh(); return tr("ui.syncSection.sync_stopped_for_this_player"); }))];
}

function viewSync(m: HTMLElement) {
  const d = form("sync", { folder: S.config.syncFolder, name: S.config.machineName });
  const name = h("input", { value: d.name, oninput: (e: Event) => (d.name = (e.target as HTMLInputElement).value) });
  m.append(h("h3", {}, tr("ui.sync.sync_between_pcs_optional")),
    h("div", { class: "panel" },
      h("p", { class: "muted small" }, tr("ui.sync.off_until_you_choose_a_folder")),
      field(tr("ui.sync.sync_folder"), ...pathInput(d.folder, (v) => (d.folder = v), false, undefined, true)), field(tr("ui.sync.this_pc_s_name"), name),
      h("div", { class: "row" },
        S.config.syncFolder ? btn(tr("ui.sync.turn_sync_off"), async () => { if (!await ask(tr("ui.sync.turn_sync_off_on_this_pc"))) return; await api.setSync("", d.name); formSaved("sync"); await refresh(); return tr("ui.sync.sync_is_off"); }) : null,
        h("span", { class: "spacer" }),
        btn(tr("ui.sync.open_sync_log"), () => api.open(`${S.root}\\logs\\sync.log`)),
        btn(tr("ui.sync.save"), async () => { await api.setSync(d.folder, d.name); formSaved("sync"); await refresh(); return d.folder ? tr("ui.sync.sync_folder_saved_now_share_a") : tr("ui.sync.sync_is_off"); }, "b primary"))));
  if (!S.config.syncFolder) return;
  const unshared = S.players.filter((x) => !x.player.syncId);
  if (unshared.length) {
    m.append(h("h3", {}, tr("ui.sync.players_on_this_pc_not_in")), h("div", { class: "panel", id: "unshared" },
      h("p", { class: "muted small" }, tr("ui.sync.sync_copies_only_shared_players_share")),
      ...unshared.map((x) => h("div", { class: "row" }, h("span", { class: "dot", style: `background:${x.player.color}` }), h("span", {}, x.player.name),
        h("span", { class: "muted small" }, x.saves ? tr("ui.sync.n_saves", { n: x.saves }) : tr("ui.sync.no_saves_yet")), h("span", { class: "spacer" }),
        btn(tr("ui.sync.share"), () => shareFlow(x.player), "b primary", { "data-share": x.player.id })))));
  }
  const list = h("div", {}, h("p", { class: "muted" }, tr("ui.sync.reading_the_sync_folder")));
  m.append(h("h3", {}, tr("ui.sync.shared_players_in_the_sync_folder")), h("div", { class: "panel" }, list));
  void api.syncRemote().then((rs) => {
    const unlinked = S.players.filter((x) => !x.player.syncId);
    list.replaceChildren(rs.length
      ? h("table", {}, h("thead", {}, h("tr", {}, h("th", {}, tr("ui.sync.player")), h("th", {}, tr("ui.sync.latest")), h("th", {}, tr("ui.sync.on_this_pc")), h("th", {}))),
        h("tbody", {}, ...rs.map((r) => {
          const local = S.players.find((x) => x.player.syncId === r.syncId);
          const target = h("select", {}, h("option", { value: "" }, tr("ui.sync.as_a_new_player")), ...unlinked.map((x) => h("option", { value: x.player.id }, tr("ui.sync.into_player", { name: x.player.name })))) as HTMLSelectElement;
          return h("tr", {},
            h("td", {}, r.name, h("div", { class: "muted small" }, tr("ui.sync.shared_by", { createdBy: r.createdBy }))),
            h("td", {}, r.latest ? `${r.latest.machine} · ${when(r.latest.created)} · ${pct(r.latest.furthest)}` : tr("ui.sync.no_saves_yet"), r.lockedBy ? h("div", { class: "muted small" }, tr("ui.sync.playing_on", { lockedBy: r.lockedBy })) : null),
            h("td", {}, local ? local.player.name : h("span", { class: "muted" }, tr("ui.sync.not_joined"))),
            h("td", {}, local ? null : h("span", { class: "row" }, target, btn(tr("ui.sync.join"), async () => {
              const id = await api.syncJoin(r.syncId, target.value || undefined);
              await api.selectPlayer(id);
              await refresh();
              return tr("ui.sync.joined_the_saves_come_in_when");
            }, "b primary"))));
        })))
      : h("p", { class: "muted" }, tr("ui.sync.no_shared_players_yet_share_one")));
  }).catch((e) => list.replaceChildren(h("p", { class: "warn" }, String(e))));
}

// ---------- archive ----------
let showAuto = false;
async function openArchive(playerId: string, tab: "saves" | "backups" | "slots" | "sessions" = "saves") {
  const A = await api.archive(playerId);
  const body = h("div");
  const others = S.players.filter((x) => x.player.id !== playerId);
  /** The name a locked player asks for, undefined for one that isn't locked, null = cancelled. */
  const confirmName = async () => (A.player.locked ? askText(tr("ui.openArchive.is_locked_type_the_name_to", { name: A.player.name })) : undefined);
  const renderSaves = () => {
    body.replaceChildren();
    body.append(h("div", { class: "row" },
      h("label", { class: "inline" }, h("input", { type: "checkbox", checked: showAuto, onchange: (e: Event) => { showAuto = (e.target as HTMLInputElement).checked; renderSaves(); } }), tr("ui.openArchive.show_autosaves")),
      h("span", { class: "spacer" }), btn(tr("ui.openArchive.open_library_folder"), () => api.open(A.libraryDir))));
    const items = A.items.filter((i) => showAuto || !i.autosave);
    const groups = new Map<string, typeof items>();
    for (const i of [...items].sort((a, b) => a.order - b.order || b.entry.info.saved.localeCompare(a.entry.info.saved))) {
      if (!groups.has(i.group)) groups.set(i.group, []);
      groups.get(i.group)!.push(i);
    }
    if (!items.length) body.append(h("p", { class: "muted" }, tr("ui.openArchive.no_archived_saves_yet_they_are")));
    for (const [g, list] of groups) {
      body.append(h("h3", {}, g));
      const t = h("table", { class: "saves" },
        h("colgroup", {}, h("col"), h("col", { style: "width:70px" }), h("col", { style: "width:92px" }), h("col", { style: "width:132px" }), h("col", { style: "width:250px" })),
        h("tr", {}, ...[tr("ui.openArchive.mission"), "%", tr("ui.openArchive.slot"), tr("ui.openArchive.saved"), ""].map((x) => h("th", {}, x))));
      for (const i of list) {
        const inf = i.entry.info;
        const own = Number(inf.slot.slice(4));
        t.append(h("tr", {},
          h("td", {}, inf.title ?? "?", i.autosave ? h("span", { class: "badge auto" }, tr("ui.badge.autosave")) : null, i.inSlot ? h("span", { class: "badge slot" }, tr("ui.badge.in_slot", { slot: i.inSlot })) : null,
            i.pinned ? h("span", { class: "badge" }, tr("ui.badge.pinned")) : null, i.note ? h("div", { class: "muted small" }, i.note) : null),
          h("td", {}, pct(inf.percent)), h("td", {}, inf.slot),
          h("td", { class: "small" }, inf.saved.replace("T", " ").slice(0, 16), inf.install ? h("div", { class: "muted" }, inf.install) : null),
          h("td", {}, h("div", { class: "row" },
            btn(tr("ui.openArchive.restore"), async () => {
              const s = await askText(tr("ui.openArchive.restore_into_which_slot_number_its", { title: inf.title, own: own }), String(own), tr("ui.openArchive.restore"));
              if (s === null || s.trim() === "") return;
              const n = Number(s);
              if (!Number.isInteger(n) || n < 0 || n > 99) return tr("ui.openArchive.not_a_slot_number");
              const name = await confirmName();
              if (name === null) return;
              const r = await api.restoreSave(playerId, i.entry.id, n === own ? null : n, name);
              await openArchive(playerId);
              return r;
            }),
            btn(i.pinned ? tr("ui.openArchive.unpin") : tr("ui.openArchive.pin"), async () => { await api.setSaveNote(playerId, i.entry.id, undefined, !i.pinned); await openArchive(playerId); }),
            btn(tr("ui.openArchive.note"), async () => { const n = await askText(tr("ui.openArchive.note"), i.note, tr("ui.paths.save")); if (n !== null) { await api.setSaveNote(playerId, i.entry.id, n); await openArchive(playerId); } }),
            others.length
              ? h("select", { onchange: (e: Event) => { const to = (e.target as HTMLSelectElement).value; if (to) void run(async () => { await api.copySave(playerId, i.entry.id, to); return tr("ui.openArchive.copied_into_the_other_player_s"); }); } },
                h("option", { value: "" }, tr("ui.openArchive.copy_to")), ...others.map((o) => h("option", { value: o.player.id }, o.player.name)))
              : null,
            btn(tr("ui.openArchive.folder"), () => api.open(i.entry.dir))))));
      }
      body.append(t);
    }
    if (A.unmatched.length) {
      body.append(h("h3", {}, tr("ui.openArchive.not_in_the_chapter_list")));
      for (const mission of A.unmatched) {
        body.append(h("div", { class: "row" }, h("span", {}, mission), h("span", { class: "spacer" }),
          h("select", { onchange: (e: Event) => { const c = (e.target as HTMLSelectElement).value; if (c) void run(async () => { await api.assignChapter(mission, c); await openArchive(playerId); }); } },
            h("option", { value: "" }, tr("ui.openArchive.assign_to_chapter")), ...A.chapters.map((c) => h("option", { value: c }, c)))));
      }
    }
  };
  const renderBackups = () => {
    body.replaceChildren(h("div", { class: "row" }, h("span", { class: "muted" }, tr("ui.openArchive.newest_kept_plus_pinned_ones", { backupKeep: S.config.backupKeep })), h("span", { class: "spacer" }), btn(tr("ui.openArchive.open_backups_folder"), () => api.open(A.backupsDir))));
    const t = h("table", {}, h("tr", {}, h("th", {}, tr("ui.openArchive.zip")), h("th", {}, tr("ui.openArchive.size")), h("th", {})));
    for (const [name, size, pinned] of A.backups) {
      t.append(h("tr", {}, h("td", {}, name, pinned ? h("span", { class: "badge" }, tr("ui.badge.pinned")) : null), h("td", {}, tr("ui.unit.mb", { n: (size / 1048576).toFixed(1) })),
        h("td", {}, h("div", { class: "row" },
          btn(pinned ? tr("ui.openArchive.unpin") : tr("ui.openArchive.pin"), async () => { await api.pinBackup(playerId, name, !pinned); await openArchive(playerId, "backups"); }),
          btn(tr("ui.openArchive.restore_whole_folder"), async () => {
            if (!await ask(tr("ui.openArchive.replace_s_saves_folder_with_the", { name: A.player.name, name2: name }))) return;
            const typed = await confirmName();
            if (typed === null) return;
            const r = await api.restoreBackup(playerId, name, typed);
            await openArchive(playerId, "backups");
            return r;
          })))));
    }
    body.append(t);
  };
  const renderSlots = () => {
    body.replaceChildren(h("div", { class: "row" }, h("span", { class: "muted small" }, A.savesDir), h("span", { class: "spacer" }), btn(tr("ui.openArchive.open_saves_folder"), () => api.open(A.savesDir))));
    const t = h("table", {}, h("tr", {}, ...[tr("ui.openArchive.slot"), "%", tr("ui.openArchive.title"), tr("ui.openArchive.version")].map((x) => h("th", {}, x))));
    for (const s of A.slots) t.append(h("tr", {}, h("td", {}, s.name), h("td", {}, pct(s.info?.percent)), h("td", {}, s.info?.title ?? "?"), h("td", {}, tr("ui.openArchive.slot_version", { v: s.version }))));
    body.append(t);
  };
  // The open view's button is coloured.
  const tabs: Record<string, [HTMLElement, () => void]> = {};
  const show = (k: string) => {
    for (const [name, [b]] of Object.entries(tabs)) b.classList.toggle("primary", name === k);
    tabs[k][1]();
  };
  // Every session's frame rate, newest first, to compare layers on the same save.
  const renderSessions = () => {
    body.replaceChildren(h("div", { class: "spinner" }));
    void api.perfSessions(playerId).then((list) => {
      if (!list.length) { body.replaceChildren(h("p", { class: "muted" }, tr("ui.sessions.none"))); return; }
      const t = h("table", { id: "sessions" }, h("tr", {}, ...[tr("ui.sessions.when"), tr("ui.perf.avg"), tr("ui.perf.low1"), tr("ui.sessions.length"), ""].map((x) => h("th", {}, x))));
      for (const s of list) {
        const p = s.details.perf;
        t.append(h("tr", {}, h("td", { class: "small" }, s.time), h("td", {}, p ? p.avgFps.toFixed(0) : "?"), h("td", {}, p ? p.low1Fps.toFixed(0) : "?"), h("td", { class: "small" }, p ? mins(Math.round(p.secs)) : ""),
          h("td", {}, h("div", { class: "row" }, btn(tr("ui.details.open"), () => detailsDialog(s.log, s.time)), btn(tr("ui.endedPanel.open_log"), () => api.open(s.log))))));
      }
      body.replaceChildren(h("p", { class: "muted small" }, tr("ui.sessions.about")), t);
    }).catch((e) => body.replaceChildren(h("p", { class: "bad" }, String(e))));
  };
  for (const [k, label, render] of [["slots", tr("ui.openArchive.live_slots"), renderSlots], ["saves", tr("ui.openArchive.all_saves"), renderSaves], ["backups", tr("ui.openArchive.backups"), renderBackups], ["sessions", tr("ui.sessions.tab"), renderSessions]] as const)
    tabs[k] = [btn(label, () => show(k), "b", { "data-tab": k }), render];
  modal(h("div", { class: "row modal-head" }, h("h2", {}, tr("ui.openArchive.saves", { name: A.player.name })), h("span", { class: "spacer" }),
    tabs.slots[0], tabs.saves[0], tabs.backups[0], tabs.sessions[0], btn(tr("ui.openArchive.close"), closeModal)), body);
  show(tab);
}

// ---------- settings ----------
function viewSettings(m: HTMLElement) {
  if (!settingsInstall) settingsInstall = S.config.defaultInstall;
  m.append(h("h2", {}, tr("ui.settings.settings")));
  const list = h("div", { class: "list" });
  list.append(h("div", { class: "muted small" }, tr("ui.settings.profiles_all_players")));
  for (const p of S.profiles)
    list.append(h("button", { class: `b ${settingsTarget?.kind === "profile" && settingsTarget.id === p.id ? "on" : ""}`, onclick: () => { settingsTarget = { kind: "profile", id: p.id }; render(); } },
      p.name, p.id === S.config.defaultProfile ? h("span", { class: "badge" }, tr("ui.badge.default")) : null));
  list.append(btn(tr("ui.settings.new_profile"), async () => {
    const n = await askText(tr("ui.settings.profile_name"));
    if (!n) return;
    const p = await api.saveProfile({ version: 1, id: "", name: n, values: {} }, false);
    settingsTarget = { kind: "profile", id: p.id };
    await refresh();
  }));
  list.append(btn(tr("ui.settings.from_a_preset"), () => presetDialog(), "b", { id: "from-preset" }));
  list.append(btn(tr("ui.settings.import_from_other_installs"), () => importIniDialog(), "b", { id: "import-ini" }));
  list.append(btn(tr("ui.settings.from_a_settings_ini"), async () => {
    const f = await pickFile(undefined, ["ini"]);
    if (!f) return;
    const n = await askText(tr("ui.settings.profile_name"), tr("ui.settings.imported"));
    if (!n) return;
    const p = await api.importProfile(n, f);
    settingsTarget = { kind: "profile", id: p.id };
    await refresh();
  }));
  list.append(h("div", { class: "muted small", style: "margin-top:12px" }, tr("ui.settings.reshade_profiles_dlss_5")));
  for (const r of S.reshadeProfiles ?? [])
    list.append(h("button", { class: `b ${settingsTarget?.kind === "reshade" && settingsTarget.id === r.id ? "on" : ""}`, "data-reshade": r.id, onclick: () => { settingsTarget = { kind: "reshade", id: r.id }; render(); } }, r.name));
  list.append(btn(tr("ui.settings.new_reshade_profile"), () => newReshadeDialog(), "b", { id: "new-reshade" }));
  list.append(h("div", { class: "muted small", style: "margin-top:12px" }, tr("ui.settings.player_overrides")));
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
    el.append(h("p", { class: "warn" }, tr("ui.renderEditor.add_an_install_first_installs_each")));
    return;
  }
  el.append(h("div", { class: "row" }, h("span", { class: "muted" }, tr("ui.renderEditor.keys_and_descriptions_from")), instSel,
    btn(tr("ui.renderEditor.read_schema_from_a_settings_ini"), async () => {
      // The layer's own settings.ini first; the file picker only when there is none yet.
      const d = await api.defaultSettingsIni(settingsInstall);
      let f = d?.exists ? d.path : null;
      if (!f) {
        toast(d ? tr("ui.renderEditor.no_default_settings_ini", { path: d.path }) : tr("ui.renderEditor.pick_layer_settings_ini"));
        f = await pickFile(d?.path.replace(/[\\/][^\\/]*$/, ""), ["ini"]);
      }
      if (!f) return;
      const n = await api.setSchemaSource(settingsInstall, f);
      render();
      return tr("ui.renderEditor.keys_read_from", { n: n, path: f });
    }, "b", { id: "read-schema" })));
  const schema: Schema | null = settingsInstall ? await api.schema(settingsInstall) : null;
  if (!schema) {
    el.append(h("p", { class: "warn" }, tr("ui.renderEditor.no_settings_schema_for_this_install")),
      btn(tr("ui.layer.make_now"), () => startRun(() => api.tool("reference", current()?.player.id, settingsInstall)), "b primary", { id: "make-reference-settings", disabled: !!S.running }));
    return;
  }
  if (!settingsTarget) {
    el.append(h("p", { class: "muted" }, tr("ui.renderEditor.pick_a_profile_or_a_player")));
    return;
  }
  const inst = S.config.installs.find((i) => i.id === settingsInstall);
  const envSet = new Set((inst?.extraEnv ?? []).map((l) => l.split("=")[0].trim()));
  const target = settingsTarget as { kind: "profile" | "player"; id: string };
  const player = target.kind === "player" ? S.players.find((c) => c.player.id === target.id)?.player : undefined;
  const profileId = target.kind === "profile" ? target.id : player?.profile || S.config.defaultProfile;
  const profile: Profile | undefined = S.profiles.find((p) => p.id === profileId);
  if (target.kind === "profile" ? !profile : !player) {
    el.append(h("p", { class: "muted" }, tr("ui.renderEditor.not_found")));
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
    h("h3", { style: "margin:0" }, target.kind === "profile" ? tr("ui.renderEditor.profile", { name: profile?.name }) : tr("ui.renderEditor.overrides", { name: player?.name, v1: profile ? tr("ui.renderEditor.on_profile", { name: profile.name }) : tr("ui.renderEditor.no_profile_chosen") })),
    h("span", { class: "spacer" }),
    h("input", { placeholder: tr("ui.renderEditor.search"), value: settingsSearch, oninput: (e: Event) => { settingsSearch = (e.target as HTMLInputElement).value; filter(); } }),
    target.kind === "profile" && profile ? btn(tr("ui.renderEditor.make_default"), async () => { await api.saveProfile(profile, true); await refresh(); }) : null,
    target.kind === "profile" && profile ? btn(tr("ui.renderEditor.rename"), async () => { const n = await askText(tr("ui.renderEditor.name"), profile.name, tr("ui.renderEditor.rename")); if (n) { await api.saveProfile({ ...profile, name: n, values }, false); await refresh(); } }) : null,
    target.kind === "profile" && profile ? btn(tr("ui.renderEditor.duplicate"), async () => {
      const n = await askText(tr("ui.renderEditor.name_of_the_copy"), copyOf(profile.name), tr("ui.renderEditor.duplicate"));
      if (!n) return;
      const c = await api.saveProfile({ ...profile, id: "", name: n, values: { ...values }, options: { ...(profile.options ?? {}) } }, false);
      settingsTarget = { kind: "profile", id: c.id };
      await refresh();
    }, "b", { id: "profile-duplicate" }) : null,
    target.kind === "profile" && profile ? btn(tr("ui.renderEditor.delete"), async () => { if (await ask(tr("ui.renderEditor.delete_profile_moved_to_to_delete", { name: profile.name }))) { await api.deleteProfile(profile.id); settingsTarget = null; await refresh(); } }, "b danger") : null));
  if (target.kind === "profile" && profile) el.append(profileLinks(profile, inst));
  for (const section of schema.sections) {
    el.append(h("h3", {}, section ? `[${section}]` : tr("ui.renderEditor.top_of_file")));
    for (const k of schema.keys.filter((x) => x.section === section)) {
      const own = values[k.key];
      const fromProfile = profile?.values[k.key];
      // Unset: "default" where the key takes it, else the value in the layer's own file.
      const takesDefault = k.values.includes("default") || k.valuesText.split(",").some((v) => v.trim() === "default");
      const shown = own ?? (target.kind === "player" ? fromProfile : undefined) ?? (takesDefault ? "default" : k.templateValue);
      const source = own !== undefined ? (target.kind === "player" ? "override" : "profile") : target.kind === "player" && fromProfile !== undefined ? "profile" : "default";
      const envWins = !!k.env && envSet.has(k.env);
      const set = (v: string) => {
        if ((takesDefault ? v === "default" : v === k.templateValue) && target.kind === "profile") delete values[k.key];
        else values[k.key] = v;
        void run(save);
      };
      const input = k.values.length
        ? h("select", { disabled: envWins, onchange: (e: Event) => set((e.target as HTMLSelectElement).value) }, ...k.values.map((v) => h("option", { value: v, selected: v === shown }, v)))
        : h("input", { value: shown, title: k.valuesText, disabled: envWins, onchange: (e: Event) => set((e.target as HTMLInputElement).value) });
      const row = h("div", { class: "key" },
        h("div", {}, h("b", {}, k.label), h("span", { class: "muted small" }, `  ${k.key}`), h("div", { class: "desc" }, k.description),
          h("div", { class: "desc" }, k.takesEffect, k.env ? tr("ui.renderEditor.wins", { env: k.env }) : "", !k.values.length && k.valuesText ? ` · ${k.valuesText}` : "")),
        h("div", {}, input,
          h("div", { class: `src ${source === "override" ? "override" : source === "profile" ? "profile" : ""}` }, envWins ? tr("ui.renderEditor.set_by_the_install_environment_wins") : tr(`ui.source.${source}`)),
          target.kind === "player" && own !== undefined ? btn(tr("ui.renderEditor.clear_override"), () => { delete values[k.key]; return save(); }) : null));
      rows.push([k, row]);
      el.append(row);
    }
  }
  if (target.kind === "profile" && profile && inst) {
    const box = h("div", { id: "profile-other-inis" });
    el.append(h("h3", {}, tr("ui.profileInis.title")), box);
    void api.layerPage(inst.id).then((pg) => {
      if (!pg.otherInis.length) { box.replaceChildren(h("p", { class: "muted small" }, tr("ui.profileInis.none", { name: inst.name }))); return; }
      const iv = structuredClone(profile.iniValues ?? {});
      box.replaceChildren(h("p", { class: "muted small" }, tr("ui.profileInis.about")), ...pg.otherInis.map((f) => {
        const vals = (iv[f.path] ??= {});
        return h("div", { "data-ini": f.path }, h("h4", {}, f.path), ...f.keys.map(([k, v]) => h("div", { class: "key" },
          h("div", {}, h("b", {}, k), f.about[k] ? h("div", { class: "desc" }, f.about[k]) : null),
          h("div", {}, h("input", { value: vals[k] ?? "", placeholder: inst.iniValues?.[f.path]?.[k] ?? v, onchange: (e: Event) => run(async () => {
            const x = (e.target as HTMLInputElement).value;
            if (x) vals[k] = x; else delete vals[k];
            await api.saveProfile({ ...profile, values, iniValues: iv }, false);
            await refresh();
          }) }), h("div", { class: "src" }, tr("ui.layer.ini_layer_value", { v: inst.iniValues?.[f.path]?.[k] ?? v }))))));
      }));
    }).catch(() => box.replaceChildren());
  }
  const unknown = Object.keys(values).filter((k) => !schema.keys.some((x) => x.key === k));
  if (unknown.length) {
    el.append(h("h3", {}, tr("ui.renderEditor.not_used_by", { name: inst?.name })));
    for (const k of unknown) el.append(h("div", { class: "key unused" }, h("div", {}, h("b", {}, k)), h("div", {}, values[k], btn(tr("ui.renderEditor.remove"), () => { delete values[k]; return save(); }))));
  }
  filter();
  // The editor is filled after an await: put the scroll position back once it is there.
  const main = document.querySelector("main");
  if (main && restoreScroll !== null) main.scrollTop = restoreScroll;
}

// ---------- installs ----------
const blankInstall = (): Install => ({ id: "", name: "", kind: S.kinds.includes("vodka") ? "vodka" : S.kinds[0] ?? "", exe: "", cacheDir: "", shaderReplace: "", dlssPath: "", streamlineDir: "", sdlPath: "", dlss5Dir: "", console: "", extraEnv: [], options: {} });

function viewInstalls(m: HTMLElement) {
  m.append(h("div", { class: "row" }, h("h2", {}, tr("ui.installs.installs")), h("span", { class: "spacer" }),
    btn(tr("ui.installs.detect_from_a_folder"), async () => {
      const f = await pickFolder();
      if (!f) return;
      showFound((await api.findInstalls(f)).filter((d) => !d.known), tr("ui.installs.nothing_new_found_in_pick_the", { f: f }));
    }, "b primary"),
    btn(tr("ui.installs.find_installs_next_to_the_launcher"), () => findDialog(), "b", { id: "find-installs" }),
    btn(tr("ui.installs.add"), () => { editingInstall = blankInstall(); layerTab = "basics"; layerInfo = null; render(); })));
  for (const f of S.setAside ?? []) m.append(h("div", { class: "warn", "data-set-aside": f }, tr("ui.installs.set_aside", { file: f })));
  const t = h("table", {}, h("tr", {}, ...[tr("ui.installs.name"), tr("ui.installs.kind"), tr("ui.installs.cache"), tr("ui.installs.status"), ""].map((x) => h("th", {}, x))));
  for (const v of S.installs) {
    const i = v.install;
    t.append(h("tr", {}, h("td", {}, i.name, i.id === S.config.defaultInstall ? h("span", { class: "badge" }, tr("ui.badge.default")) : null),
      h("td", {}, i.kind), h("td", { class: "small" }, i.cacheDir, v.sharesCacheWith.length ? h("div", { class: "muted" }, tr("ui.installs.shared_with", { sharesCacheWith: v.sharesCacheWith.join(", ") })) : null),
      h("td", { class: "small" }, v.problems.length ? h("span", { class: "bad" }, v.problems.join(" ")) : h("span", { class: layerStatus(v) === tr("ui.layer.ready") ? "ok" : "warn" }, layerStatus(v)), ...(v.warnings ?? []).map((w) => h("div", { class: "warn" }, `⚠ ${w}`)), v.hasSchema ? (v.reference ? h("div", { class: "muted" }, tr("ui.layer.list_from_own_file")) : null) : h("div", { class: "muted" }, tr("ui.installs.no_settings_schema_yet"))),
      h("td", {}, h("div", { class: "row" },
        btn(tr("ui.installs.edit"), () => { editingInstall = structuredClone(i); layerTab = "basics"; layerInfo = null; render(); setTimeout(() => document.getElementById("layer-page")?.scrollIntoView({ block: "start" })); }),
        btn(tr("ui.installs.duplicate"), () => { editingInstall = { ...structuredClone(i), id: "", name: copyOf(i.name), dataDir: "" }; layerTab = "basics"; layerInfo = null; render(); }),
        btn(tr("ui.installs.check"), () => afterAddInstall(i, false)),
        btn(tr("ui.installs.folder"), () => api.open(i.exe)),
        btn(tr("ui.installs.remove"), async () => { if (await ask(tr("ui.installs.remove_from_the_list_its_files", { name: i.name }))) { await api.removeInstall(i.id); await refresh(); } }, "b danger")))));
  }
  if (!S.installs.length) t.append(h("tr", {}, h("td", { colspan: "5", class: "muted" }, tr("ui.installs.no_installs_yet_use_detect_from"))));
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
  const status = h("div", { class: "muted small", id: "find-status" }, tr("ui.findDialog.looking"));
  const box = h("input", { type: "checkbox", id: "find-wider", checked: wider, onchange: () => void run(() => findDialog((box as HTMLInputElement).checked)) });
  modal(h("h2", {}, tr("ui.findDialog.installs_next_to_the_launcher")),
    h("p", { class: "muted small" }, tr("ui.findDialog.looks_in_larp_and_vodka_folders", { exeDir: S.exeDir, near: near })),
    h("label", { class: "check", style: "display:flex;gap:8px" }, box, h("span", {}, tr("ui.findDialog.also_look_one_folder_further_up", { further: further }))),
    h("div", { class: "bar", id: "find-bar", style: "margin:10px 0 4px" }, bar), status, list,
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.findDialog.close"), closeModal)));
  findProgress = (done, total, folder) => {
    bar.style.width = `${total ? (done / total) * 100 : 100}%`;
    status.textContent = folder ? tr("ui.findDialog.of", { v0: done + 1, total: total, folder: folder }) : tr("ui.findDialog.folder_searched", { total: total });
  };
  const found = await api.findInstalls(undefined, wider);
  findProgress = null;
  bar.style.width = "100%";
  if (!document.body.contains(list)) return;
  const use = (f: Detected) => { editingInstall = f.install; detectedNotes = f; closeModal(); view = "installs"; render(); };
  list.replaceChildren(...(found.length ? found.map((f) => h("div", { class: "row", "data-found": f.install.name },
    h("span", {}, h("b", {}, f.install.name), ` · ${f.install.kind} · ${f.layout}`, f.known ? h("span", { class: "badge" }, tr("ui.findDialog.already_added")) : null, h("div", { class: "muted small" }, f.install.exe)),
    h("span", { class: "spacer" }), f.known ? null : btn(tr("ui.findDialog.use"), () => use(f), "b primary")))
    : [h("p", { class: "muted" }, wider ? tr("ui.findDialog.no_installs_found") : tr("ui.findDialog.no_installs_found_tick_the_box"))]));
  status.textContent = tr("ui.findDialog.install_found_not_added_yet", { length: found.length, length2: found.filter((f) => !f.known).length });
}
let findProgress: ((done: number, total: number, folder: string) => void) | null = null;
void listen<{ done: number; total: number; folder: string }>("find-progress", (ev) => findProgress?.(ev.payload.done, ev.payload.total, ev.payload.folder));

let detectedNotes: Detected | null = null;
function showFound(found: Detected[], none: string) {
  if (!found.length) return none;
  const use = (f: Detected) => { editingInstall = f.install; detectedNotes = f; closeModal(); render(); };
  if (found.length === 1) { use(found[0]); return tr("ui.showFound.filled_in_from_the_folder_check"); }
  modal(h("h2", {}, tr("ui.showFound.found")), h("p", { class: "muted" }, tr("ui.showFound.pick_one_to_fill_in_the")),
    ...found.map((f) => h("div", { class: "row" },
      h("span", {}, h("b", {}, f.install.name), ` · ${f.install.kind} · ${f.layout}`, h("div", { class: "muted small" }, f.install.exe)),
      h("span", { class: "spacer" }), btn(tr("ui.showFound.use"), () => use(f)))));
}

type LayerTab = "basics" | "files" | "launch" | "inis" | "preload";
let layerTab: LayerTab = "basics";
/** What the open layer page loaded for its layer (its data folder, ini files, options found). */
let layerInfo: { id: string; page: LayerPage | null; files: InstallFiles | null; libraries?: libs.LayerLibrary[] } | null = null;
let foundSearch = "";

const kb = (b: number) => (b >= 2 ** 30 ? tr("ui.unit.gb", { n: (b / 2 ** 30).toFixed(1) }) : b >= 2 ** 20 ? tr("ui.unit.mb", { n: (b / 2 ** 20).toFixed(0) }) : tr("ui.unit.kb", { n: b ? Math.max(1, Math.round(b / 1024)) : 0 }));
/** A command line as typed: double quotes around arguments with spaces. */
const joinArgs = (a?: string[]) => (a ?? []).map((x) => (/\s/.test(x) ? `"${x}"` : x)).join(" ");
const lineName = (l: string) => l.split("=")[0].trim();

/** Loads what the layer page shows beside the layer's own fields, then draws the page again. */
async function loadLayerInfo(id: string) {
  layerInfo = { id, page: null, files: null };
  const [page, files, libraries] = await Promise.all([api.layerPage(id).catch(() => null), api.installFiles(id).catch(() => null), libs.ofLayer(id).catch(() => [])]);
  if (layerInfo?.id !== id) return;
  layerInfo = { id, page, files, libraries };
  if (editingInstall?.id === id) render();
}

/** A layer's page: tabs for its basics, files, launch options, settings files and preload.
 *  Save keeps every tab's changes; Cancel drops them. */
function installForm(d: Install) {
  d.options ??= {};
  d.fileDirs ??= {};
  d.fileCopy ??= {};
  d.iniValues ??= {};
  d.globalOff ??= [];
  d.foundEnv ??= {};
  if (d.id && layerInfo?.id !== d.id) void loadLayerInfo(d.id);
  const info = d.id && layerInfo?.id === d.id ? layerInfo : null;
  const kind = S.kindDefs?.[d.kind];
  const ver = d.id ? layerVersion(d.id) : null;
  const iv = S.installs.find((x) => x.install.id === d.id);
  const mk = h("input", { type: "checkbox" }) as HTMLInputElement;
  const tabs: [LayerTab, string][] = [["basics", tr("ui.layer.tab_basics")], ["files", tr("ui.layer.tab_files")], ["launch", tr("ui.layer.tab_launch")], ["inis", tr("ui.layer.tab_inis")], ["preload", tr("ui.layer.tab_preload")]];
  const body = h("div", { class: "layer-tab", id: `layer-tab-${layerTab}` });
  const draw = () => {
    body.id = `layer-tab-${layerTab}`;
    body.replaceChildren(...(layerTabBody(d, layerTab, info, kind, ver, mk).filter(Boolean) as (Node | string)[]));
    for (const b of tabBar.querySelectorAll("button")) b.classList.toggle("primary", b.getAttribute("data-layer-tab") === layerTab);
  };
  const tabBar = h("div", { class: "row tabs", id: "layer-tabs" }, ...tabs.map(([k, label]) => h("button", { class: "b", "data-layer-tab": k, onclick: () => { layerTab = k; draw(); } }, label)));
  draw();
  return h("div", { class: "panel", id: "layer-page" },
    h("div", { class: "row" }, h("h3", { style: "margin:0" }, d.id ? tr("ui.installForm.edit", { name: d.name }) : tr("ui.installForm.new_install")),
      iv ? h("span", { class: "muted small" }, layerStatus(iv)) : null, h("span", { class: "spacer" }),
      d.id ? btn(tr("ui.installs.folder"), () => api.open(d.exe)) : null),
    tabBar, body,
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.installForm.cancel"), () => { editingInstall = null; detectedNotes = null; layerInfo = null; render(); }),
      btn(tr("ui.installForm.save"), async () => {
        const isNew = !d.id;
        const saved = await api.saveInstall(d, mk.checked);
        editingInstall = null;
        detectedNotes = null;
        layerInfo = null;
        await refresh();
        if (isNew) await afterAddInstall(saved, true);
        else return tr("ui.layer.saved", { name: saved.name });
      }, "b primary")));
}

/** One line on a layer's state for the Layers table and its page. */
function layerStatus(v: InstallView): string {
  if (v.problems.length) return v.problems[0];
  const k = S.kindDefs?.[v.install.kind];
  if (!v.reference && writesList(k)) return tr("ui.layer.needs_first_preload");
  return tr("ui.layer.ready");
}

/** Layers that write their own settings.ini (with its comments) on a first start. */
/** The layer writes its settings list itself on a short first start. */
const writesList = (k?: Kind) => k?.settingsList?.how === "short-start";

function layerTabBody(d: Install, tab: LayerTab, info: typeof layerInfo, kind: Kind | undefined, ver: string | null, mk: HTMLInputElement): Kid[] {
  const intro = (text: string) => h("p", { class: "muted small" }, text);
  const loading = () => h("div", { class: "spinner" });
  if (tab === "basics") {
    const path = (k: "exe" | "cacheDir" | "dataDir" | "ownLog", file = false) => pathInput(d[k] ?? "", (v) => (d[k] = v), file, file ? (k === "exe" ? ["exe"] : ["log", "txt"]) : undefined);
    const name = h("input", { value: d.name, oninput: (e: Event) => (d.name = (e.target as HTMLInputElement).value) });
    const kindSel = h("select", { onchange: (e: Event) => { d.kind = (e.target as HTMLSelectElement).value; render(); } }, ...S.kinds.map((k) => h("option", { value: k, selected: k === d.kind }, k)));
    const consoleSel = h("select", { onchange: (e: Event) => (d.console = (e.target as HTMLSelectElement).value) },
      ...[["", tr("ui.installForm.layer_default")], ["series-x", tr("ui.installForm.series_x")], ["series-s", tr("ui.installForm.series_s")]].map(([v, l]) => h("option", { value: v, selected: v === d.console }, l)));
    const data = path("dataDir");
    (data[0] as HTMLInputElement).placeholder = info?.page?.dataDir ?? tr("ui.layer.data_default");
    (data[0] as HTMLInputElement).id = "install-data-dir";
    const own = path("ownLog", true);
    (own[0] as HTMLInputElement).id = "install-own-log";
    return [intro(tr("ui.layer.basics_about")),
      field(tr("ui.installForm.name"), name), field(tr("ui.installForm.kind"), kindSel), field(tr("ui.installForm.executable"), ...path("exe", true)), field(tr("ui.installForm.cache_folder"), ...path("cacheDir")),
      field(tr("ui.layer.data_folder"), ...data), h("p", { class: "muted small" }, tr("ui.layer.data_folder_about")),
      field(tr("ui.installForm.console"), consoleSel),
      field(tr("ui.layer.own_log"), ...own), h("p", { class: "muted small" }, tr("ui.layer.own_log_about")),
      field(tr("ui.installForm.make_default"), mk),
      detectedNotes && detectedNotes.install === d ? h("div", { class: "detected" },
        h("div", { class: "small" }, h("b", {}, tr("ui.installForm.detected_layout", { layout: detectedNotes.layout }))),
        ...detectedNotes.found.map((x) => h("div", { class: "muted small" }, `✓ ${x}`)),
        ...detectedNotes.check.map((x) => h("div", { class: "warn small" }, `⚠ ${x}`)),
        detectedNotes.gameDir && !S.gameExeFound ? h("div", { class: "row small" }, tr("ui.installForm.game_folder_from_the_script", { gameDir: detectedNotes.gameDir }),
          btn(tr("ui.installForm.use_it"), async () => { await api.savePaths({ gameDir: detectedNotes!.gameDir!, gameExeName: S.config.gameExeName, playersRoot: S.config.playersRoot, backupKeep: S.config.backupKeep, saveManagerDir: S.config.saveManagerDir, theme: S.config.theme }); await refresh(); return tr("ui.installForm.game_folder_set"); })) : null) : null];
  }
  if (tab === "files") {
    const path = (k: "shaderReplace" | "dlssPath" | "streamlineDir" | "sdlPath" | "dlss5Dir") => pathInput(d[k] ?? "", (v) => (d[k] = v));
    const dlss5Path = path("dlss5Dir");
    (dlss5Path[0] as HTMLInputElement).placeholder = tr("ui.installForm.dlss5_default");
    (dlss5Path[0] as HTMLInputElement).id = "install-dlss5-dir";
    const rows = !d.id ? [h("p", { class: "muted" }, tr("ui.layer.save_first"))] : !info?.files ? [loading()] : info.files.files.map((r) => fileRow(d, r));
    const shared = d.id && info?.files ? info.libraries ?? [] : [];
    return [intro(tr("ui.layer.files_about")), libs.layerBar(d.id, shared), ...rows, ...libs.otherRows(d.id, shared, info?.files?.files ?? []),
      fold("layer-folders", { id: "layer-folders" }, tr("ui.layer.folders"),
        field(tr("ui.installForm.shader_replace"), ...path("shaderReplace")), field(tr("ui.installForm.dlss_folder"), ...path("dlssPath")), field(tr("ui.installForm.streamline_folder"), ...path("streamlineDir")), field(tr("ui.installForm.sdl_folder"), ...path("sdlPath")),
        field(tr("ui.installForm.dlss5_folder"), ...dlss5Path))];
  }
  if (tab === "launch") return launchTab(d, info, kind, ver);
  if (tab === "inis") {
    if (!d.id) return [intro(tr("ui.layer.inis_about")), h("p", { class: "muted" }, tr("ui.layer.save_first"))];
    const pg = info?.page;
    if (!pg) return [intro(tr("ui.layer.inis_about")), loading()];
    const cur = current();
    const make = (again: boolean) => btn(again ? tr("ui.layer.make_again") : tr("ui.layer.make_now"), async () => {
      if (again) await api.referenceSetAside(d.id);
      editingInstall = null;
      layerInfo = null;
      await startRun(() => api.tool("reference", cur?.player.id, d.id));
    }, again ? "b" : "b primary", { id: "make-reference", disabled: !!S.running });
    const files = pg.otherInis.map((f) => {
      const vals = (d.iniValues![f.path] ??= {});
      return h("div", { class: "panel inner", "data-ini": f.path }, h("h4", { style: "margin:0 0 6px" }, f.path),
        ...f.keys.map(([k, v]) => h("div", { class: "key" },
          h("div", {}, h("b", {}, k), f.about[k] ? h("div", { class: "desc" }, f.about[k]) : null),
          h("div", {}, h("input", { value: vals[k] ?? "", placeholder: v, "data-ini-key": k, oninput: (e: Event) => { const x = (e.target as HTMLInputElement).value; if (x) vals[k] = x; else delete vals[k]; } }),
            h("div", { class: "src" }, tr("ui.layer.ini_layer_value", { v }))))));
    });
    return [intro(tr("ui.layer.inis_about")),
      h("div", { class: "row", id: "reference" }, pg.reference ? h("span", { class: "ok" }, `✓ ${tr("ui.layer.reference_found")}`) : h("span", { class: "warn" }, tr("ui.layer.reference_missing")),
        h("span", { class: "spacer" }), pg.reference ? btn(tr("ui.layer.open_it"), () => api.open(pg.reference!)) : null, make(!!pg.reference), btn(tr("ui.layer.open_data_folder"), () => api.open(pg.dataDir))),
      h("p", { class: "muted small" }, pg.reference ? pg.reference : tr("ui.layer.reference_about")),
      h("h4", {}, tr("ui.layer.other_inis")),
      files.length ? h("p", { class: "muted small" }, tr("ui.layer.other_inis_about")) : h("p", { class: "muted small" }, tr("ui.layer.no_other_inis")),
      ...files];
  }
  // Preload & pipelines.
  const modes = kind?.preloadModes ?? [];
  const pg = info?.page;
  return [intro(tr("ui.layer.preload_about")),
    modes.length ? h("div", { id: "preload-modes" }, ...modes.map((m) => h("div", { style: "margin:6px 0" }, h("b", {}, m.label), h("div", { class: "muted small" }, m.about)))) : h("p", { class: "muted" }, tr("ui.layer.no_preload_modes")),
    kind?.pipelineLibrary ? h("h4", {}, tr("ui.library.title")) : null,
    kind?.pipelineLibrary ? (!d.id ? h("p", { class: "muted" }, tr("ui.layer.save_first")) : !pg ? loading() : h("div", { id: "layer-library" },
      h("p", {}, pg.libraryMissing ? tr("ui.library.layer_missing", { n: pg.libraryMissing.toLocaleString(), total: pg.libraryPipelines.toLocaleString() }) : tr("ui.library.layer_has_all", { total: pg.libraryPipelines.toLocaleString() })),
      h("div", { class: "row" }, btn(tr("ui.library.copy_in"), async () => {
        const n = await api.pipelineSeed(d.id);
        await loadLayerInfo(d.id);
        return tr("ui.library.copied_in", { n: n.toLocaleString(), name: d.name });
      }, "b primary", { id: "library-copy-in", disabled: !pg.libraryMissing || !!S.running }), h("span", { class: "muted small" }, tr("ui.library.copy_in_about"))))) : null];
}

/** One runtime on the Files tab: found or not, where, how the layer gets it, and its buttons. */
function fileRow(d: Install, r: FileResult): HTMLElement {
  const where = d.fileDirs![r.component] ?? "";
  const copy = d.fileCopy![r.component] ?? "";
  const folderName = r.folder.replace(/^.*[\\/]/, "") || ".";
  const whereSel = h("select", { "data-file-where": r.component, onchange: async (e: Event) => {
    if ((e.target as HTMLSelectElement).value === "chosen") {
      const f = await pickFolder(where || r.folder);
      if (f) d.fileDirs![r.component] = f;
    } else delete d.fileDirs![r.component];
    render();
  } }, h("option", { value: "", selected: !where }, tr("ui.files.where_auto")), h("option", { value: "chosen", selected: !!where }, where ? tr("ui.files.where_chosen", { dir: where }) : tr("ui.files.where_choose")));
  const howSel = h("select", { "data-file-how": r.component, onchange: (e: Event) => {
    const v = (e.target as HTMLSelectElement).value;
    if (v) d.fileCopy![r.component] = v; else delete d.fileCopy![r.component];
  } }, h("option", { value: "", selected: !copy }, tr("ui.files.how_told")),
    ...[...new Set([folderName, "dlss", "."])].map((sub) => h("option", { value: sub, selected: copy === sub }, sub === "." ? tr("ui.files.how_copy_exe") : tr("ui.files.how_copy", { sub }))));
  const exeDir = exeFolder(d);
  const args = scriptArgs(r.script, exeDir);
  const lib = layerInfo?.libraries?.find((l) => l.components.includes(r.component));
  if (lib && r.sharedFrom) return libs.sharedRow(d.id, lib, r);
  return h("div", { class: "checkline", "data-component": r.component },
    h("div", { class: "row" }, h("span", { class: CLS[r.status] }, ICON[r.status]), h("b", {}, r.label), r.required ? h("span", { class: "badge" }, tr("ui.badge.required")) : null,
      h("span", { class: "small" }, r.detail), h("span", { class: "spacer" }),
      btn(tr("ui.files.find"), () => findFileDialog(d, r), "b small", { "data-find": r.component }),
      btn(tr("ui.files.import"), async () => {
        const f = await pickFile(undefined, ["dll"]);
        if (!f) return;
        const to = await api.importComponentFile(d.id, r.component, f);
        await loadLayerInfo(d.id);
        return tr("ui.files.imported", { to });
      }, "b small"),
      r.status === "ok" ? null : btn(tr("ui.files.get"), () => runScript(r.script, args, () => loadLayerInfo(d.id)), "b small", { title: r.script })),
    h("div", { class: "muted small" }, r.purpose, " · ", r.folder),
    h("div", { class: "row small" }, h("span", {}, tr("ui.files.where")), whereSel, h("span", {}, tr("ui.files.how")), howSel, lib ? libs.shareButton(d.id, lib) : null),
    r.copyBlocked?.length ? h("div", { class: "row warn small" }, tr("ui.files.copy_blocked", { files: r.copyBlocked.join(", "), to: r.copyTo ?? "" }), h("span", { class: "spacer" }),
      btn(tr("ui.files.replace"), async () => { const n = await api.replaceFileCopies(d.id, r.component); await loadLayerInfo(d.id); return tr("ui.files.replaced", { n }); }, "b small danger")) : null,
    r.component === "FrameWarp" ? h("div", { class: "muted small" }, tr("ui.files.framewarp_note")) : null);
}

/** "Find on this PC": copies of a runtime's file in other layers, NVIDIA's folder and Downloads. */
async function findFileDialog(d: Install, r: FileResult) {
  modal(h("h2", {}, tr("ui.files.find_title", { label: r.label })), h("div", { class: "spinner" }));
  const found = await api.findComponentFiles(r.component).catch((e) => { closeModal(); throw e; });
  const use = (p: string) => async () => {
    d.fileDirs![r.component] = p.replace(/[\\/][^\\/]*$/, "");
    closeModal();
    render();
    return tr("ui.files.use_done", { dir: d.fileDirs![r.component] });
  };
  modal(h("h2", {}, tr("ui.files.find_title", { label: r.label })),
    found.length ? h("div", {}, ...found.map((f) => h("div", { class: "row", "data-found-file": f.path },
      h("span", {}, h("b", {}, f.path), h("div", { class: f.known ? "ok small" : "warn small" }, f.known ? tr("ui.files.known_build") : tr("ui.files.other_build"), " · ", kb(f.bytes), f.layer ? ` · ${f.layer}` : "")),
      h("span", { class: "spacer" }), btn(tr("ui.files.use"), use(f.path), "b primary"),
      btn(tr("ui.files.copy_here"), async () => { const to = await api.importComponentFile(d.id, r.component, f.path); closeModal(); await loadLayerInfo(d.id); return tr("ui.files.imported", { to }); }))))
      : h("p", { class: "muted" }, tr("ui.files.none_found")),
    h("p", { class: "muted small" }, tr("ui.files.use_about")),
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.findDialog.close"), closeModal)));
}

/** The Launch options tab: named options, options found in the layer, command line, every-layer
 *  lines and the extra environment. */
function launchTab(d: Install, info: typeof layerInfo, kind: Kind | undefined, ver: string | null): Kid[] {
  const opts = optionFields(d.kind, d.options, () => tr("ui.installForm.layer_default"), ver);
  const pg = info?.page;
  const named = new Set((kind?.launchOptions ?? []).map((o) => o.env).filter(Boolean) as string[]);
  // Found in the layer.
  const foundBox = h("div", { id: "found-options" });
  const drawFound = (found: Found | null | undefined) => {
    if (!d.id) { foundBox.replaceChildren(h("p", { class: "muted" }, tr("ui.layer.save_first"))); return; }
    if (!found) {
      foundBox.replaceChildren(h("p", { class: "muted small" }, tr("ui.found.not_yet")),
        btn(tr("ui.found.look"), async () => { foundBox.replaceChildren(h("div", { class: "spinner" })); const f = await api.discoverOptions(d.id, false); if (layerInfo?.page) layerInfo.page.found = f; render(); }, "b primary", { id: "found-look" }));
      return;
    }
    const vars = found.vars.filter((v) => !named.has(v.name));
    const list = h("div", { class: "found-list" });
    const fill = () => {
      const q = foundSearch.toLowerCase();
      const set = vars.filter((v) => d.foundEnv![v.name]);
      const match = vars.filter((v) => !d.foundEnv![v.name] && (!q || `${v.name} ${v.about}`.toLowerCase().includes(q)))
        .sort((a, b) => (a.source === b.source ? a.name.localeCompare(b.name) : a.source === "docs" ? -1 : 1));
      const shown = [...set, ...match.slice(0, q ? 80 : 30)];
      list.replaceChildren(...shown.map((v) => h("div", { class: "key", "data-found-var": v.name },
        h("div", {}, h("b", { class: "mono" }, v.name), h("span", { class: "badge" }, v.source === "docs" ? tr("ui.found.documented") : tr("ui.found.in_program")),
          h("div", { class: "desc" }, v.about || tr("ui.found.undocumented")), v.values || v.default ? h("div", { class: "desc" }, [v.values && tr("ui.found.values", { v: v.values }), v.default && tr("ui.found.default", { v: v.default })].filter(Boolean).join(" · ")) : null),
        h("div", {}, h("input", { value: d.foundEnv![v.name] ?? "", placeholder: v.default || tr("ui.found.unset"), oninput: (e: Event) => { const x = (e.target as HTMLInputElement).value.trim(); if (x) d.foundEnv![v.name] = x; else delete d.foundEnv![v.name]; } })))),
        match.length > shown.length - set.length ? h("p", { class: "muted small" }, tr("ui.found.more", { n: match.length - (shown.length - set.length) })) : "");
    };
    foundBox.replaceChildren(
      h("div", { class: "row" }, h("input", { placeholder: tr("ui.renderEditor.search"), value: foundSearch, id: "found-search", oninput: (e: Event) => { foundSearch = (e.target as HTMLInputElement).value; fill(); } }),
        h("span", { class: "muted small" }, tr("ui.found.count", { docs: vars.filter((v) => v.source === "docs").length, exe: vars.filter((v) => v.source === "exe").length })), h("span", { class: "spacer" }),
        btn(tr("ui.found.look_again"), async () => { foundBox.replaceChildren(h("div", { class: "spinner" })); const f = await api.discoverOptions(d.id, true); if (layerInfo?.page) layerInfo.page.found = f; render(); })),
      h("p", { class: "muted small" }, tr("ui.found.about")), list);
    fill();
  };
  drawFound(pg?.found);
  // Command line.
  const flags = pg?.found?.flags ?? [];
  const argBox = h("input", { id: "layer-args", value: joinArgs(d.args), placeholder: "--stream-budget 6000", oninput: (e: Event) => { d.args = [(e.target as HTMLInputElement).value]; preview(); } }) as HTMLInputElement;
  const gameBox = h("input", { id: "layer-game-args", value: joinArgs(d.gameArgs), oninput: (e: Event) => { d.gameArgs = [(e.target as HTMLInputElement).value]; preview(); } }) as HTMLInputElement;
  const shown = h("div", { class: "mono small", id: "command-preview" });
  const preview = () => {
    const exe = d.exe.replace(/^.*[\\/]/, "") || "layer.exe";
    const play = (kind?.play ?? []).filter((a) => !a.startsWith("{") && a !== "--");
    shown.textContent = [exe, ...play, argBox.value.trim(), "--", gameBox.value.trim()].filter(Boolean).join(" ").replace(/ --$/, "");
  };
  preview();
  const add = (f: FoundFlag) => () => { argBox.value = `${argBox.value.trim()} ${f.flag}${f.value ? " " : ""}`.trim(); d.args = [argBox.value]; preview(); argBox.focus(); };
  const cmd = fold("layer-command-line", { id: "layer-command-line" }, tr("ui.layer.command_line"),
    h("p", { class: "muted small" }, tr("ui.layer.command_line_about")),
    field(tr("ui.layer.args"), argBox), field(tr("ui.layer.game_args"), gameBox),
    h("p", { class: "small" }, tr("ui.layer.command_preview")), shown,
    flags.length ? h("div", { id: "help-flags" }, h("p", { class: "muted small" }, tr("ui.layer.help_flags")),
      ...flags.filter((f) => !["--execute", "--console", "--lang"].includes(f.flag) && (!f.verb || f.verb === (kind?.play?.[0] ?? ""))).map((f) => h("div", { class: "row small", "data-flag": f.flag },
        h("b", { class: "mono" }, `${f.flag}${f.value ? ` ${f.value}` : ""}`), h("span", { class: "muted" }, f.about), h("span", { class: "spacer" }), btn(tr("ui.layer.add_flag"), add(f), "b small")))) : h("p", { class: "muted small" }, tr("ui.layer.help_flags_none")));
  // Every layer.
  const glob = S.config.globalEnv ?? [];
  const every = fold("layer-every", { id: "layer-every" }, tr("ui.everyLayer.on_layer_title", { n: glob.filter((g) => g.on).length }),
    glob.length ? h("div", {}, ...glob.map((g) => h("label", { class: "check", style: "display:flex;gap:8px;margin:4px 0", "data-global": g.line },
      h("input", { type: "checkbox", checked: !d.globalOff!.includes(lineName(g.line)), disabled: !g.on, onchange: (e: Event) => {
        const n = lineName(g.line);
        d.globalOff = d.globalOff!.filter((x) => x !== n);
        if (!(e.target as HTMLInputElement).checked) d.globalOff.push(n);
      } }), h("span", { class: g.on ? "mono" : "mono muted" }, g.line), g.on ? null : h("span", { class: "muted small" }, tr("ui.everyLayer.off_everywhere"))))) : h("p", { class: "muted small" }, tr("ui.everyLayer.none_yet")),
    h("p", { class: "muted small" }, tr("ui.everyLayer.on_layer_about")));
  const env = h("textarea", { oninput: (e: Event) => (d.extraEnv = (e.target as HTMLTextAreaElement).value.split(/\r?\n/)) }, d.extraEnv.join("\n"));
  const envIni = pg?.envIni ? h("div", { class: "warn", id: "env-ini" }, tr("ui.layer.env_ini", { path: pg.envIni, names: Object.keys(pg.envIniValues).join(", ") || "-" })) : null;
  return [h("p", { class: "muted small" }, tr("ui.layer.launch_about")), envIni,
    opts.length ? h("h4", {}, tr("ui.installForm.launch_options")) : null,
    opts.length ? h("p", { class: "muted small" }, tr("ui.installForm.layer_default_leaves_the_variable_unset")) : null,
    ...opts,
    fold("layer-found", { id: "layer-found" }, tr("ui.found.title", { n: Object.keys(d.foundEnv!).length }), foundBox),
    cmd, every,
    fold("layer-advanced", { id: "layer-advanced" }, tr("ui.layer.advanced"),
      field(tr("ui.installForm.extra_environment_name_value_per_line"), env),
      h("p", { class: "muted small" }, tr("ui.installForm.changing_a_larp_value_changes_the")))];
}

/** Options & paths → For every layer: NAME=value lines passed to every layer, each with a tick. */
function everyLayerPanel(): HTMLElement {
  const { lines } = form("every-layer", { lines: (S.config.globalEnv ?? []) as GlobalVar[] });
  const list = h("div", { id: "every-layer-list" });
  const draw = () => list.replaceChildren(...lines.map((g, i) => h("div", { class: "row", "data-every": String(i) },
    h("input", { type: "checkbox", checked: g.on, title: tr("ui.everyLayer.on"), onchange: (e: Event) => (g.on = (e.target as HTMLInputElement).checked) }),
    h("input", { class: "mono", style: "flex:1", value: g.line, placeholder: "LARP_RT=HARDWARE", oninput: (e: Event) => (g.line = (e.target as HTMLInputElement).value) }),
    btn(tr("ui.everyLayer.remove"), () => { lines.splice(i, 1); draw(); }, "b small"))),
    lines.length ? "" : h("p", { class: "muted small" }, tr("ui.everyLayer.none_yet")));
  draw();
  return h("div", { class: "panel", id: "every-layer" }, h("h3", { style: "margin-top:0" }, tr("ui.everyLayer.title")),
    h("p", { class: "muted small" }, tr("ui.everyLayer.about")), list,
    h("div", { class: "row" }, btn(tr("ui.everyLayer.add"), () => { lines.push({ line: "", on: true }); draw(); (list.querySelector("[data-every]:last-child input.mono") as HTMLInputElement | null)?.focus(); }),
      h("span", { class: "spacer" }),
      btn(tr("ui.launcherOptions.save"), async () => {
        const bad = lines.find((g) => g.line.trim() && !/^[A-Za-z_][A-Za-z0-9_]*=/.test(g.line.trim()));
        if (bad) throw new Error(tr("ui.everyLayer.bad_line", { line: bad.line }));
        await api.saveGlobalEnv(lines.filter((g) => g.line.trim()));
        formSaved("every-layer");
        await refresh();
        return tr("ui.launcherOptions.saved");
      }, "b primary", { id: "every-layer-save" })));
}

// ---------- Prepare ----------
function preloadModesOf(inst: Install | null): PreloadMode[] {
  return (inst && S.kindDefs?.[inst.kind]?.preloadModes) || [];
}

/** The preparation running now, if one is. */
const activeJob = () => (S?.job && S.job.ok === null ? S.job : null);

/** Starts a preparation; the back end runs its steps, this only shows them. */
async function startPrepare(p: Player, inst: Install, choice: string) {
  closeModal();
  await startRun(async () => { S.job = await api.prepareStart(p.id, inst.id, choice); return S.job; });
}

/** The choices: Quick and Full, what is still to fix on this PC, and the single steps folded shut. */
function prepareDialog(p: Player, inst: Install, st: PrepareStatus | null) {
  const go = (choice: string, label: string, cls: string) => btn(label, () => startPrepare(p, inst, choice), cls, { disabled: !!S.running || !!activeJob(), "data-prepare": choice });
  const row = (choice: string, title: string, about: string, best: boolean) => h("div", { class: "checkline" },
    h("div", { class: "row" }, h("b", {}, title), best ? h("span", { class: "badge" }, tr("ui.preload.recommended")) : null, h("span", { class: "spacer" }),
      go(choice, st?.state === "partly" && st.choice === choice ? tr("ui.prepare.continue") : tr("ui.preload.run"), best ? "b primary" : "b")),
    h("div", { class: "muted small" }, about));
  const modes = preloadModesOf(inst);
  const fixes = h("div", { id: "prepare-fixes" });
  modal(h("h2", {}, tr("ui.prepare.title", { name: inst.name })),
    h("p", { class: "muted small" }, tr("ui.prepare.about")),
    fixes,
    st?.noDrawn ? h("p", { class: "warn small", id: "prepare-no-drawn" }, tr("ui.prepare.no_drawn")) : null,
    ...(st?.two === false
      ? [row("quick", tr("ui.prepare.prepare"), tr("ui.prepare.one_about"), true)]
      : [row("quick", tr("ui.prepare.quick"), tr("ui.prepare.quick_about"), true), row("full", tr("ui.prepare.full"), tr("ui.prepare.full_about"), false)]),
    modes.length > 1 ? h("details", { id: "prepare-advanced" }, h("summary", {}, tr("ui.prepare.advanced")),
      h("p", { class: "muted small" }, tr("ui.prepare.advanced_about")),
      ...modes.map((m) => h("div", { class: "checkline", "data-preload-mode": m.id },
        h("div", { class: "row" }, h("b", {}, m.label), h("span", { class: "spacer" }), go(`mode:${m.id}`, tr("ui.preload.run"), "b")),
        h("div", { class: "muted small" }, m.about)))) : null,
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.findDialog.close"), closeModal)));
  // Asked for now, before hours of work, and not in the middle of it.
  void api.checks(["nvprofile"], inst.id).then((cs) => {
    const c = cs.find((x) => x.id === "nvprofile" && x.fix && x.status !== "ok");
    if (!c) return;
    const line = h("div", { class: "warn small", id: "prepare-nvprofile" }, `⚠ ${c.title}: ${c.detail} `,
      btn(c.fix!, async () => { const r = await api.fix("nvprofile", inst.id); line.remove(); return r; }, "b small"));
    fixes.append(line);
  }).catch(() => undefined);
}

/** What the last preparation came to, beside the button; asked for after the page is drawn. */
function prepareStatusLine(p: Player, inst: Install | null, got: (s: PrepareStatus) => void) {
  const el = h("div", { class: "small", id: "prepare-status" });
  if (!inst) return el;
  void api.prepareStatus(p.id, inst.id).then((s) => {
    got(s);
    const cls = { none: "muted", ready: "ok", stale: "warn", partly: "warn" }[s.state];
    el.append(h("span", { class: cls }, s.state === "stale" ? tr("ui.prepare.stale", { why: s.changed.join(", ") })
      : s.state === "ready" ? tr("ui.prepare.ready", { when: when(s.date) }) : tr(`ui.prepare.${s.state}`)));
    if (s.state !== "none" && s.notes.length) el.append(h("div", { class: "muted small" }, ...s.notes.map((n) => h("div", {}, n))));
  }).catch(() => undefined);
  return el;
}

const STEP_MARK: Record<string, string> = { waiting: "○", running: "▶", done: "✓", warned: "⚠", nothing: "⚠", failed: "✗", stopped: "■" };
/** The steps of the running preparation, or of the last one. */
function jobPanel(j: PrepareJob) {
  const name = (id: string) => {
    const known = ["check", "reference", "seed", "translate", "preload"].find((k) => id === k || id.startsWith(`${k}:`));
    return known ? tr(`ui.prepare.step.${known}`) : id;
  };
  return h("div", { class: "panel", id: "job" },
    h("h3", { style: "margin-top:0" }, j.ok === null ? tr("ui.prepare.running", { name: j.installName }) : j.ok ? tr("ui.prepare.finished", { name: j.installName }) : tr("ui.prepare.not_finished", { name: j.installName })),
    ...j.steps.map((s) => h("div", { "data-step": s.id, "data-state": s.state, class: s.state === "failed" || s.state === "nothing" ? "bad" : s.state === "waiting" ? "muted" : "" },
      `${STEP_MARK[s.state]} ${name(s.id)}`, s.note ? h("div", { class: "muted small", style: "white-space:pre-line;margin-left:18px" }, s.note) : null)),
    j.ok === null && !S.running ? h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.runPanel.stop"), () => stopRun(false), "b", { disabled: j.stopping, id: "job-stop" })) : null);
}

/** Stop: the layer closes, and the back end starts no later step. */
const stopRun = (force: boolean) => api.stop(force);

// ---------- Tools: pipeline library, portable copy ----------
function libraryPanel(): HTMLElement {
  const box = h("div", { id: "library" }, h("div", { class: "spinner" }));
  const show = async () => {
    const l = await api.pipelineLibrary();
    box.replaceChildren(
      h("p", {}, l.pipelines ? tr("ui.library.holds", { n: l.pipelines.toLocaleString(), size: kb(l.bytes) }) : tr("ui.library.empty")),
      l.sources.length ? h("table", {}, h("tr", {}, h("th", {}, tr("ui.library.layer")), h("th", {}, tr("ui.library.added")), h("th", {}, tr("ui.library.when"))),
        ...l.sources.map((s) => h("tr", {}, h("td", {}, s.layer), h("td", {}, s.added.toLocaleString()), h("td", { class: "small" }, when(s.time))))) : "",
      h("div", { class: "row" }, btn(tr("ui.library.collect_now"), async () => { const n = await api.pipelineCollectAll(); await show(); return tr("ui.library.collected", { n: n.toLocaleString() }); }, "b", { id: "library-collect" }),
        btn(tr("ui.modsDialog.open_folder"), () => api.open(l.folder))));
  };
  void show().catch((e) => box.replaceChildren(h("p", { class: "bad" }, String(e))));
  return h("div", { class: "panel" }, h("p", { class: "muted small" }, tr("ui.library.about")), box);
}

async function portableDialog() {
  // Measuring every layer's folder and cache can take a while: say what is happening meanwhile.
  modal(h("h2", {}, tr("ui.portable.title")), h("div", { class: "spinner" }), h("p", { class: "muted", id: "portable-indexing" }, tr("ui.portable.indexing")));
  const plan = await api.portablePlan().catch((e) => { closeModal(); throw e; });
  const req: PortableRequest = { dest: "", layers: plan.layers.map((l) => ({ id: l.id, cache: "small" })), library: true, profiles: true, players: false };
  const size = h("b", { id: "portable-size" });
  const total = () => {
    let b = 0;
    for (const c of req.layers) {
      const l = plan.layers.find((x) => x.id === c.id)!;
      b += l.layerBytes + (c.cache === "whole" ? l.cacheBytes : c.cache === "small" ? l.smallBytes : 0);
    }
    if (req.library) b += plan.libraryBytes;
    if (req.profiles) b += plan.profilesBytes;
    if (req.players) b += plan.playersBytes;
    size.textContent = kb(b);
  };
  const dest = h("input", { id: "portable-dest", style: "flex:1", placeholder: tr("ui.portable.dest_pick"), oninput: (e: Event) => (req.dest = (e.target as HTMLInputElement).value.trim()) }) as HTMLInputElement;
  const tick = (label: string, on: boolean, set: (v: boolean) => void, note: string, id: string) =>
    h("label", { class: "check", style: "display:flex;gap:8px;margin:4px 0" }, h("input", { type: "checkbox", id, checked: on, onchange: (e: Event) => { set((e.target as HTMLInputElement).checked); total(); } }), h("span", {}, label, h("span", { class: "muted small" }, ` · ${note}`)));
  const layerRows = plan.layers.map((l) => {
    const c = req.layers.find((x) => x.id === l.id)!;
    const inc = { on: true };
    const sel = h("select", { "data-portable-cache": l.id, onchange: (e: Event) => { c.cache = (e.target as HTMLSelectElement).value as "small"; total(); } },
      h("option", { value: "small", selected: true }, tr("ui.portable.cache_small", { size: kb(l.smallBytes) })),
      h("option", { value: "whole" }, tr("ui.portable.cache_whole", { size: kb(l.cacheBytes) })),
      h("option", { value: "none" }, tr("ui.portable.cache_none")));
    return h("div", { class: "row", "data-portable-layer": l.id },
      h("input", { type: "checkbox", checked: true, onchange: (e: Event) => {
        inc.on = (e.target as HTMLInputElement).checked;
        req.layers = inc.on ? [...req.layers, c] : req.layers.filter((x) => x.id !== l.id);
        total();
      } }), h("b", {}, l.name), h("span", { class: "muted small" }, kb(l.layerBytes)), h("span", { class: "spacer" }), sel);
  });
  const bar = h("div", { style: "width:0%" });
  const status = h("div", { class: "muted small", id: "portable-status" });
  portableProgress = (p) => { bar.style.width = `${p.total ? (p.done / p.total) * 100 : 100}%`; status.textContent = `${tr("ui.portable.progress", { done: kb(p.done), total: kb(p.total), left: kb(Math.max(0, p.total - p.done)) })} · ${tr("ui.portable.copying_file", { file: p.file.split(/[\\/]/).slice(-2).join("\\") })}`; };
  const go = btn(tr("ui.portable.copy"), async () => {
    if (!req.dest) throw new Error(tr("ui.portable.dest_pick"));
    go.setAttribute("disabled", "");
    status.textContent = tr("ui.portable.starting");
    try {
      const out = await api.portableMake(req);
      status.textContent = tr("ui.portable.done", { dest: out });
      return tr("ui.portable.done", { dest: out });
    } finally { go.removeAttribute("disabled"); }
  }, "b primary", { id: "portable-go" });
  modal(h("h2", {}, tr("ui.portable.title")), h("p", { class: "muted small" }, tr("ui.portable.about")),
    h("h3", {}, tr("ui.portable.step_where")),
    h("div", { class: "row" }, dest, btn(tr("ui.portable.choose"), async () => { const f = await pickFolder(); if (f) { req.dest = f; dest.value = f; } })),
    h("h3", {}, tr("ui.portable.step_what")), ...layerRows,
    h("p", { class: "muted small" }, tr("ui.portable.cache_about")),
    plan.sharedBytes ? h("p", { class: "muted small", id: "portable-shared" }, tr("ui.portable.shared", { size: kb(plan.sharedBytes) })) : null,
    tick(tr("ui.portable.library"), req.library, (v) => (req.library = v), kb(plan.libraryBytes), "portable-library"),
    tick(tr("ui.portable.profiles"), req.profiles, (v) => (req.profiles = v), kb(plan.profilesBytes), "portable-profiles"),
    tick(tr("ui.portable.players"), req.players, (v) => (req.players = v), tr("ui.portable.players_note", { size: kb(plan.playersBytes) }), "portable-players"),
    h("h3", {}, tr("ui.portable.step_copy")),
    h("p", {}, tr("ui.portable.total"), " ", size),
    h("div", { class: "bar", style: "margin:8px 0 4px" }, bar), status,
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.findDialog.close"), closeModal), go));
  total();
}
let portableProgress: ((p: { done: number; total: number; file: string }) => void) | null = null;
void listen<{ done: number; total: number; file: string }>("portable-progress", (ev) => portableProgress?.(ev.payload));

// ---------- frame-rate details ----------
/** A small line or scatter chart, drawn here (nothing is downloaded). */
function chart(points: [number, number][], opts: { scatter?: boolean; xLabel: string; yLabel: string; id: string }): HTMLElement {
  const W = 560, H = 180, L = 44, B = 28, T = 8, R = 8;
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", `0 0 ${W} ${H}`);
  svg.setAttribute("class", "chart");
  svg.setAttribute("id", opts.id);
  const el = (tag: string, a: Record<string, string | number>, text?: string) => {
    const e = document.createElementNS(ns, tag);
    for (const [k, v] of Object.entries(a)) e.setAttribute(k, String(v));
    if (text !== undefined) e.textContent = text;
    svg.append(e);
    return e;
  };
  if (!points.length) return h("p", { class: "muted small" }, tr("ui.details.no_data"));
  const xs = points.map((p) => p[0]), ys = points.map((p) => p[1]);
  const [x0, x1] = [Math.min(...xs), Math.max(...xs) || 1];
  const y1 = Math.max(...ys) * 1.05 || 1;
  const X = (x: number) => L + ((x - x0) / (x1 - x0 || 1)) * (W - L - R);
  const Y = (y: number) => T + (1 - y / y1) * (H - T - B);
  for (let i = 0; i <= 4; i++) {
    const v = (y1 * i) / 4;
    el("line", { x1: L, x2: W - R, y1: Y(v), y2: Y(v), class: "grid" });
    el("text", { x: L - 4, y: Y(v) + 4, "text-anchor": "end", class: "axis" }, v.toFixed(0));
  }
  el("text", { x: L, y: H - 6, class: "axis" }, `${x0.toFixed(0)}`);
  el("text", { x: W - R, y: H - 6, "text-anchor": "end", class: "axis" }, `${x1.toFixed(0)} ${opts.xLabel}`);
  el("text", { x: L + 4, y: T + 10, class: "axis" }, opts.yLabel);
  if (opts.scatter) for (const [x, y] of points) el("circle", { cx: X(x), cy: Y(y), r: 2.2, class: "dot" });
  else el("polyline", { points: points.map(([x, y]) => `${X(x).toFixed(1)},${Y(y).toFixed(1)}`).join(" "), class: "line" });
  return h("div", { class: "chart-box" }, svg as unknown as HTMLElement);
}

async function detailsDialog(log: string, title?: string) {
  const d = await api.perfDetails(log);
  if (!d) return tr("ui.details.none");
  const t0 = d.samples.find((s) => s.t > 0)?.t ?? 0;
  const mm = (t: number) => (t0 && t ? (t - t0) / 60 : 0);
  const reading = d.fpsPer1000Draws != null && d.correlation != null
    ? ((v) => Math.abs(d.correlation!) >= 0.5 ? tr("ui.details.draws_strong", v) : Math.abs(d.correlation!) >= 0.2 ? tr("ui.details.draws_some", v) : tr("ui.details.draws_weak", v))({ n: Math.abs(d.fpsPer1000Draws).toFixed(1), dir: d.fpsPer1000Draws >= 0 ? tr("ui.details.drops") : tr("ui.details.rises") })
    : tr("ui.details.draws_none");
  modal(h("div", { class: "row modal-head" }, h("h2", {}, title ?? tr("ui.details.title")), h("span", { class: "spacer" }), btn(tr("ui.findDialog.close"), closeModal)),
    d.perf ? perfPanel(d.perf) : null,
    h("h3", {}, tr("ui.details.over_time")), chart(d.samples.map((s, i) => [t0 ? mm(s.t) : i, s.fps]), { xLabel: tr("ui.details.min"), yLabel: tr("ui.details.fps"), id: "chart-time" }),
    h("h3", {}, tr("ui.details.vs_draws")), h("p", { id: "draws-reading" }, reading),
    chart(d.samples.filter((s) => s.draws != null).map((s) => [s.draws!, s.fps]), { scatter: true, xLabel: tr("ui.details.draws"), yLabel: tr("ui.details.fps"), id: "chart-draws" }),
    d.bands.length ? h("table", { id: "bands" }, h("tr", {}, h("th", {}, tr("ui.details.draws_band")), h("th", {}, tr("ui.details.avg_fps")), h("th", {}, tr("ui.details.reports"))),
      ...d.bands.map((b) => h("tr", {}, h("td", {}, `${b.drawsFrom.toFixed(0)}–${b.drawsTo.toFixed(0)}`), h("td", {}, b.avgFps.toFixed(1)), h("td", {}, String(b.count))))) : null,
    h("h3", {}, tr("ui.details.other")),
    h("p", {}, [d.avgPreparingMs != null && tr("ui.details.preparing", { ms: d.avgPreparingMs.toFixed(2) }), d.mostBeingMade != null && tr("ui.details.being_made", { n: d.mostBeingMade.toLocaleString() })].filter(Boolean).join(" · ") || tr("ui.details.no_data")),
    d.worst.length ? h("div", {}, h("h3", {}, tr("ui.details.worst")), h("table", { id: "worst" }, h("tr", {}, h("th", {}, tr("ui.details.at")), h("th", {}, tr("ui.details.fps")), h("th", {}, tr("ui.details.draws")), h("th", {}, tr("ui.details.pipelines_being_made"))),
      ...d.worst.map((s) => h("tr", {}, h("td", {}, t0 ? tr("ui.details.at_min", { m: mm(s.t).toFixed(1) }) : "?"), h("td", {}, s.fps.toFixed(1)), h("td", {}, s.draws != null ? s.draws.toFixed(0) : "?"), h("td", {}, s.beingMade != null ? String(s.beingMade) : "?"))))) : null);
}

const ICON: Record<string, string> = { ok: "✓", warn: "⚠", bad: "✗", info: "ℹ" };
const CLS: Record<string, string> = { ok: "ok", warn: "warn", bad: "bad", info: "muted" };

/** A check's result, with its fix button. */
function checkRow(c: Check, installId?: string, after?: () => void): HTMLElement {
  return h("div", { class: "checkrow", "data-check": c.id },
    h("div", { class: "row" }, h("span", { class: CLS[c.status] }, ICON[c.status]), h("b", {}, c.title), c.admin ? h("span", { class: "badge", title: tr("ui.checkRow.its_fix_or_the_check_itself") }, tr("ui.checkRow.admin_badge")) : null,
      h("span", { class: "spacer" }),
      c.fix ? btn(c.fix, async () => {
        if (c.admin && !(await ask(tr("ui.checkRow.windows_will_ask_for_administrator_rights", { fix: c.fix, v1: c.reboot ? tr("ui.checkRow.it_takes_effect_after_a_restart") : "" }), tr("ui.checkRow.continue")))) return;
        const r = await api.fix(c.id, installId);
        const again = await api.checks([c.id], installId);
        if (again[0]) checkResults[c.id] = again[0];
        after?.();
        return r;
      }, "b primary") : null),
    h("div", { class: "muted small" }, c.detail));
}

/** A script's arguments for a layer: its exe folder, and for DLSS 5 the layer's own folder if set. */
function scriptArgs(script: string, exeDir: string, dlss5Dir?: string | null, gpu = "Auto") {
  return script.toLowerCase() === "get-dlss5.cmd" && dlss5Dir ? [exeDir, gpu || "Auto", dlss5Dir] : script.toLowerCase() === "get-dlss5.cmd" && gpu !== "Auto" ? [exeDir, gpu] : [exeDir];
}

function fileRows(f: InstallFiles, exeDir: string, again?: () => unknown): HTMLElement {
  const t = h("table", { class: "files" }, h("tr", {}, ...["", tr("ui.fileRows.component"), tr("ui.fileRows.result"), ""].map((x) => h("th", {}, x))));
  for (const r of f.files) {
    const [script, args] = r.sharedFrom ? libs.getArgs([r.component], r.sharedFrom) : [r.script, scriptArgs(r.script, exeDir, f.dlss5Dir)];
    const cmd = [`"${f.scriptsDir}\\${script}"`, ...args.map((a) => `"${a}"`)].join(" ");
    t.append(h("tr", { "data-component": r.component }, h("td", { class: CLS[r.status] }, ICON[r.status]), h("td", {}, h("b", {}, r.label), r.required ? h("span", { class: "badge" }, tr("ui.badge.required")) : null, h("div", { class: "muted small" }, r.purpose)),
      h("td", { class: "small" }, r.detail),
      h("td", {}, r.status === "ok" ? null : h("div", { class: "stack" },
        btn(tr("ui.fileRows.run"), () => runScript(script, args, again), "b primary", { "data-run-script": script, title: script }),
        btn(tr("ui.fileRows.copy_command"), async () => { await navigator.clipboard.writeText(cmd); return tr("ui.fileRows.copied", { cmd: cmd }); }, "b", { title: cmd })))));
  }
  return h("div", {}, checkRow(f.game), f.shaders ? checkRow(f.shaders) : null, t,
    h("p", { class: "muted small" }, tr("ui.fileRows.the_launcher_downloads_nothing_the_scripts")),
    h("div", { class: "row" }, btn(tr("ui.fileRows.open_scripts_folder"), () => api.open(f.scriptsDir)), btn(tr("ui.fileRows.open_install_folder"), () => api.open(exeDir))));
}

const exeFolder = (i: Install) => i.exe.replace(/[\\/][^\\/]*$/, "");

/** After an install is added (or Check is pressed): its files, then the PC checks that need administrator rights. */
async function afterAddInstall(inst: Install, added: boolean) {
  modal(h("h2", {}, tr("ui.afterAddInstall.checking", { name: inst.name })), h("div", { class: "spinner" }));
  const f = await api.installFiles(inst.id).catch((e) => { closeModal(); throw e; });
  filesResult = f;
  if (!checkInfos.length) checkInfos = await api.checkList();
  const admin = checkInfos.filter((c) => c.admin);
  const adminBox = h("div", { id: "admin-checks" },
    h("p", { class: "muted small" }, tr("ui.afterAddInstall.their_fixes_need_administrator_rights_so", { v0: admin.map((c) => c.title).join(", ") })),
    h("div", { class: "row" }, btn(tr("ui.afterAddInstall.run_these_checks"), async () => {
      adminBox.replaceChildren(h("div", { class: "spinner" }));
      const res = await api.checks(admin.map((c) => c.id), inst.id);
      for (const c of res) checkResults[c.id] = c;
      adminBox.replaceChildren(...(res.length ? res.map((c) => checkRow(c, inst.id)) : [h("p", { class: "muted" }, tr("ui.afterAddInstall.nothing_to_check_on_this_pc"))]));
    }, "b primary")));
  const kindDef = S.kindDefs?.[inst.kind];
  const lib = added && kindDef?.pipelineLibrary ? await api.layerPage(inst.id).catch(() => null) : null;
  const libBox = lib && lib.libraryMissing ? h("div", { class: "panel inner", id: "offer-library" },
    h("p", {}, tr("ui.library.offer", { n: lib.libraryMissing.toLocaleString() })),
    h("div", { class: "row" }, btn(tr("ui.library.offer_yes"), async () => {
      const n = await api.pipelineSeed(inst.id);
      libBox!.replaceChildren(h("p", { class: "ok" }, tr("ui.library.copied_in", { n: n.toLocaleString(), name: inst.name })));
    }, "b primary"))) : null;
  modal(h("h2", {}, added ? tr("ui.afterAddInstall.added", { name: inst.name }) : `${inst.name}`), libBox, h("h3", {}, tr("ui.afterAddInstall.install_files")), fileRows(f, exeFolder(inst), async () => { const f2 = await api.installFiles(inst.id); document.querySelector(".modal table.files")?.parentElement?.replaceWith(fileRows(f2, exeFolder(inst))); }),
    h("h3", {}, tr("ui.afterAddInstall.pc_checks_that_need_administrator_rights")), adminBox,
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.afterAddInstall.close"), closeModal, "b primary")));
}

// ---------- paths & import ----------
function viewPaths(m: HTMLElement) {
  const c = form("paths", { gameDir: S.config.gameDir, gameExeName: S.config.gameExeName, playersRoot: S.config.playersRoot, backupKeep: S.config.backupKeep, saveManagerDir: S.config.saveManagerDir, theme: S.config.theme });
  const keep = h("input", { type: "number", min: "1", value: c.backupKeep, oninput: (e: Event) => (c.backupKeep = Number((e.target as HTMLInputElement).value)) });
  const exeName = h("input", { value: c.gameExeName, oninput: (e: Event) => (c.gameExeName = (e.target as HTMLInputElement).value) });
  const theme = h("select", { onchange: (e: Event) => (c.theme = (e.target as HTMLSelectElement).value) }, ...[["dark", tr("ui.paths.theme_dark")], ["light", tr("ui.paths.theme_light")]].map(([t, l]) => h("option", { value: t, selected: t === c.theme }, l)));
  m.append(h("h2", {}, tr("ui.paths.paths_import")),
    h("div", { class: "panel" },
      field(tr("ui.paths.game_folder"), ...pathInput(c.gameDir, (v) => (c.gameDir = v), false, undefined, true)), field(tr("ui.paths.game_exe_name"), exeName),
      field(tr("ui.paths.players_folder"), ...pathInput(c.playersRoot, (v) => (c.playersRoot = v), false, undefined, true)), field(tr("ui.paths.backups_kept_per_player"), keep),
      field(tr("ui.paths.save_manager_folder_import_players_can"), ...pathInput(c.saveManagerDir, (v) => (c.saveManagerDir = v), false, undefined, true)), field(tr("ui.paths.theme"), theme),
      h("p", { class: "muted small" }, tr("ui.paths.launcher_data", { root: S.root, v1: S.portable ? tr("ui.paths.portable_paths_inside_the_launcher_folder") : tr("ui.paths.not_portable_put_portable_flag_beside") })),
      h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.paths.save"), async () => { await api.savePaths(c); formSaved("paths"); await refresh(); return tr("ui.paths.saved"); }, "b primary"))));
  m.append(libs.folderPanel());
  m.append(launcherOptions());
  m.append(everyLayerPanel());
  viewSync(m);
  const cur = current();
  m.append(h("h3", {}, tr("ui.paths.import_into", { v0: cur ? cur.player.name : tr("ui.paths.pick_a_player_first") })));
  if (!cur) return;
  const id = cur.player.id;
  m.append(h("div", { class: "panel" },
    h("p", {}, tr("ui.paths.saves_folder_copies_never_moves_a")),
    h("div", { class: "row" },
      btn(tr("ui.paths.larp_s_default_folder"), async () => {
        const f = await api.defaultSavesFolder();
        if (!await ask(tr("ui.paths.copy_into", { f: f, name: cur.player.name }))) return;
        const r = await api.importSaves(id, f);
        await refresh();
        return r;
      }),
      btn(tr("ui.paths.choose_a_saves_folder"), async () => {
        const f = await pickFolder();
        if (!f) return;
        const r = await api.importSaves(id, f);
        await refresh();
        return r;
      })),
    h("p", {}, tr("ui.paths.save_manager_library_copies_saves_ps1")),
    h("div", { class: "row" }, btn(tr("ui.paths.import_library"), async () => {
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
  const o = form("launcher", { showFps: S.config.showFps ?? true, minimizeWhilePlaying: S.config.minimizeWhilePlaying ?? false, checksBeforePlay: { ...(S.config.checksBeforePlay ?? {}) } as Record<string, boolean> });
  const box = h("div", { class: "panel", id: "launcher-options" }, h("h3", { style: "margin-top:0" }, tr("ui.launcherOptions.launcher_options")));
  const tick = (label: string, on: boolean, set: (v: boolean) => void, note: string, id: string) =>
    h("label", { class: "check", style: "display:flex;gap:8px;margin:4px 0" }, h("input", { type: "checkbox", id, checked: on, onchange: (e: Event) => set((e.target as HTMLInputElement).checked) }), h("span", {}, label, h("span", { class: "muted small" }, ` · ${note}`)));
  box.append(
    tick(tr("ui.launcherOptions.show_fps_and_frame_time_while"), o.showFps, (v) => (o.showFps = v), tr("ui.launcherOptions.from_the_layer_s_own_log"), "opt-fps"),
    tick(tr("ui.launcherOptions.minimize_while_playing"), o.minimizeWhilePlaying, (v) => (o.minimizeWhilePlaying = v), tr("ui.launcherOptions.the_launcher_stays_idle_no_log"), "opt-minimize"),
    h("h4", {}, tr("ui.launcherOptions.checks_before_play")));
  const list = h("div", { id: "before-play" });
  box.append(list, h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.launcherOptions.save"), async () => { await api.saveLauncherOptions(o); formSaved("launcher"); await refresh(); return tr("ui.launcherOptions.saved"); }, "b primary")));
  const fill = () => list.replaceChildren(...checkInfos.map((c) => {
    const on = o.checksBeforePlay[c.id] ?? !c.admin;
    return tick(c.title, on, (v) => (o.checksBeforePlay[c.id] = v), c.admin ? tr("ui.launcherOptions.off_by_default", { about: c.about }) : c.about, `bp-${c.id}`);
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
    modal(h("h2", {}, tr("ui.modsDialog.mods")), h("p", {}, tr("ui.modsDialog.s_layer_doesn_t_load_native", { installName: v.installName })), h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.modsDialog.close"), closeModal)));
    return;
  }
  const again = () => modsDialog(playerId);
  const reshade = async (scope: string) => {
    if (!(await ask(tr("ui.modsDialog.experimental_reshade_is_loaded_by_the"), tr("ui.modsDialog.pick_files")))) return;
    const dll = await pickFile(undefined, ["dll"]);
    if (!dll) return;
    const addons = await pickFiles(["addon64"]);
    const r = await api.modsAddReshade(scope, playerId, dll, addons);
    await again();
    return tr("ui.modsDialog.added", { v0: r.join(", ") });
  };
  const table = (scope: string, files: ModFile[]) => {
    if (!files.length) return h("p", { class: "muted small" }, tr("ui.modsDialog.empty"));
    return h("table", { class: "mods", "data-scope": scope }, ...files.map((f) => h("tr", { "data-mod": f.name },
      h("td", {}, h("input", { type: "checkbox", checked: f.enabled, title: f.enabled ? tr("ui.modsDialog.on_click_to_turn_off_renamed") : tr("ui.modsDialog.off"), onchange: (e: Event) => run(async () => { await api.modSetEnabled(scope, playerId, f.name, (e.target as HTMLInputElement).checked); await again(); }) })),
      h("td", {}, f.name, f.kind === "addon" ? h("span", { class: "badge" }, tr("ui.modsDialog.reshade_add_on")) : null, !f.loadedByLayer && f.enabled && f.kind !== "addon" ? h("span", { class: "badge" }, tr("ui.modsDialog.not_loaded_by_the_layer")) : null),
      h("td", { class: "muted small" }, tr("ui.unit.kb", { n: (f.bytes / 1024).toFixed(0) })),
      h("td", {}, btn(tr("ui.modsDialog.remove"), async () => { if (!(await ask(tr("ui.modsDialog.move_to_to_delete", { name: f.name })))) return; await api.modRemove(scope, playerId, f.name); await again(); }, "b danger")))));
  };
  const section = (scope: string, title: string, dir: string, files: ModFile[]) => h("div", { class: "panel", "data-scope": scope },
    h("div", { class: "row" }, h("b", {}, title), h("span", { class: "spacer" }),
      btn(tr("ui.modsDialog.open_folder"), () => api.open(dir)),
      btn(tr("ui.modsDialog.add_files"), async () => { const f = await pickFiles(["dll", "asi", "ini", "json", "toml", "txt", "addon64"]); if (!f.length) return; await api.modsAdd(scope, playerId, f); await again(); }),
      btn(tr("ui.modsDialog.reshade_renodx"), () => reshade(scope))),
    h("div", { class: "muted small" }, dir), table(scope, files));
  const modeLabel: Record<string, string> = { "": tr("ui.modsDialog.the_install_s_mods_folder"), player: tr("ui.modsDialog.this_player_s_folder_then_the"), off: tr("ui.modsDialog.no_mods_larp_no_mods") };
  modal(h("h2", {}, tr("ui.modsDialog.mods_2", { v0: player?.name ?? playerId })),
    h("p", { class: "muted small" }, tr("ui.modsDialog.loaded_at_start_every_dll_and", { v0: player?.name ?? tr("ui.modsDialog.this_player"), v1: modeLabel[v.mode] ?? v.mode })),
    section("install", tr("ui.modsDialog.mods_folder_every_player", { installName: v.installName }), v.installDir, v.installFiles),
    v.playerFolders ? section("player", tr("ui.modsDialog.s_own_folder", { v0: player?.name ?? tr("ui.modsDialog.player") }), v.playerDir, v.playerFiles) : null,
    v.alsoLoaded.length ? h("div", { class: "panel", id: "mods-also" }, h("b", {}, tr("ui.modsDialog.also_loaded_by_the_layer")),
      h("p", { class: "muted small" }, tr("ui.modsDialog.the_layer_reads_these_too_by")),
      ...v.alsoLoaded.map((d) => h("div", { class: "row" }, h("span", { class: "small" }, d), h("span", { class: "spacer" }), btn(tr("ui.modsDialog.open_folder"), () => api.open(d))))) : null,
    v.vise ? h("div", { class: "panel", id: "mods-vise" }, h("div", { class: "row" }, h("b", {}, tr("ui.modsDialog.vise")), h("span", { class: "spacer" }),
      h("label", { class: "check" }, h("input", { type: "checkbox", checked: v.vise === "on", onchange: (e: Event) => run(async () => { await api.modsSetVise(playerId, (e.target as HTMLInputElement).checked); await again(); }) }), h("span", {}, v.vise === "on" ? tr("ui.modsDialog.on") : tr("ui.modsDialog.off")))),
      h("p", { class: "muted small" }, tr("ui.modsDialog.turned_off_by_renaming_its_xinput1"))) : null,
    ...v.notes.map((n) => h("div", { class: "warn", style: "margin:8px 0" }, `⚠ ${n}`)),
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.modsDialog.close"), closeModal, "b primary")));
}

// ---------- DLSS 5 ----------
/** DLSS 5 (experimental): its own folder beside the layer, filled by Get-DLSS5.cmd or from files
 *  picked here; turned on per install or per player as the "dlss5" launch option. */
async function dlss5Dialog(playerId: string) {
  const v = await api.dlss5(playerId);
  const cur = S.players.find((c) => c.player.id === playerId);
  const again = () => dlss5Dialog(playerId);
  const st = v.status;
  const tier: Record<string, string> = { RTX50: tr("ui.dlss5Dialog.rtx_50"), "RTX20-40": tr("ui.dlss5Dialog.rtx_20_30_40") };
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
    ...[["", tr("ui.dlss5Dialog.profile_s", { v0: pickLabel(profilePick(curProf) || "off") })], ...pickChoices()]
      .map(([val, l]) => h("option", { value: val, selected: val === ownPick }, l)));
  if (!v.supported) {
    modal(h("h2", {}, tr("ui.dlss5Dialog.dlss_5")), h("p", {}, tr("ui.dlss5Dialog.s_layer_doesn_t_load_mods", { installName: v.installName })), h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.dlss5Dialog.close"), closeModal)));
    return;
  }
  const dlArgs = (gpu = "Auto") => scriptArgs("Get-DLSS5.cmd", v.exeDir, v.ownDir, gpu);
  const cmd = `scripts\\Get-DLSS5.cmd ${dlArgs().map((a) => `"${a}"`).join(" ")}`;
  modal(h("h2", {}, tr("ui.dlss5Dialog.dlss_5_experimental")),
    h("p", { class: "small" }, tr("ui.dlss5Dialog.dlss_5_neural_rendering_through_reshade")),
    h("div", { class: "panel", id: "dlss5-files" },
      h("div", { class: "row" }, h("b", {}, st.ready ? tr("ui.dlss5Dialog.ready") : st.exists ? tr("ui.dlss5Dialog.incomplete") : tr("ui.dlss5Dialog.not_set_up")), h("span", { class: "spacer" }), h("span", { class: "muted small" }, st.folder)),
      ...st.files.map((f) => h("div", { class: `small ${f.present ? "" : f.required ? "bad" : "muted"}`, "data-dlss5-file": f.name },
        `${f.present ? "✓" : f.required ? "✗" : "–"} ${f.name}: ${f.about}`)),
      st.model ? h("div", { class: "small", id: "dlss5-model" }, tr("ui.dlss5Dialog.model", { modelLabel: st.modelLabel })) : null,
      st.model && v.gpuTier && st.model !== "other" && st.model !== v.gpuTier
        ? h("div", { class: "bad small" }, tr("ui.dlss5Dialog.this_pc_s_card_is_run", { v0: tier[v.gpuTier], cmd: cmd, gpuTier: v.gpuTier }), " ",
          btn(tr("ui.dlss5Dialog.run_for_card", { tier: tier[v.gpuTier] }), () => runScript("Get-DLSS5.cmd", dlArgs(v.gpuTier), again), "b", { id: "dlss5-run-tier" })) : null),
    h("h3", {}, tr("ui.dlss5Dialog.get_the_files")),
    h("p", { class: "small" }, tr("ui.dlss5Dialog.run_this_from_the_launcher_s")),
    h("div", { class: "row cmd-row" }, h("pre", { class: "small", id: "dlss5-cmd" }, cmd),
      h("div", { class: "stack" },
        btn(tr("ui.fileRows.run"), () => runScript("Get-DLSS5.cmd", dlArgs(), again), "b primary", { id: "dlss5-run" }),
        btn(tr("ui.fileRows.copy_command"), async () => { await navigator.clipboard.writeText(cmd); return tr("ui.fileRows.copied", { cmd }); }, "b", { id: "dlss5-copy" }))),
    h("div", { class: "row" },
      btn(tr("ui.dlss5Dialog.add_files_i_downloaded"), async () => {
        const files = await pickFiles(["dll", "addon64"]);
        if (!files.length) return;
        const r = await api.dlss5AddFiles(playerId, files);
        await again();
        return r;
      }, "b", { id: "dlss5-add" }),
      btn(tr("ui.dlss5Dialog.copy_dlss_from_the_normal_folder"), async () => { const r = await api.dlss5CopyDlss(playerId); await again(); return r; }, "b", { title: v.dlssDir }),
      h("span", { class: "spacer" }),
      st.exists ? btn(tr("ui.dlss5Dialog.remove"), async () => { if (!(await ask(tr("ui.dlss5Dialog.move_to_to_delete", { folder: st.folder })))) return; const r = await api.dlss5Remove(playerId); await again(); return r; }, "b danger") : null),
    h("h3", {}, tr("ui.dlss5Dialog.turn_it_on")),
    field(tr("ui.dlss5Dialog.for", { v0: cur?.player.name ?? tr("ui.dlss5Dialog.this_player") }), playerSel),
    h("div", { class: "row" }, h("span", { class: "muted small" }, tr("ui.dlss5Dialog.keep_this_look_apart_from_others")), h("span", { class: "spacer" }),
      btn(tr("ui.dlss5Dialog.save_this_reshade_setup_as_a"), async () => { const n = await askText(tr("ui.dlss5Dialog.reshade_profile_name"), tr("ui.dlss5Dialog.dlss_5")); if (!n) return; const v2 = await api.reshadeFromDlss5(playerId, n); closeModal(); settingsTarget = { kind: "reshade", id: v2.id }; view = "settings"; await refresh(); return tr("ui.dlss5Dialog.reshade_profile_made", { name: v2.name }); }, "b", { id: "dlss5-save-reshade" })),
    h("p", { class: "muted small" }, tr("ui.dlss5Dialog.off_unless_a_settings_profile_or", { v0: v.onForPlayer === "on" ? tr("ui.dlss5Dialog.now_on") : tr("ui.dlss5Dialog.now_off"), v1: cur?.player.name ?? tr("ui.dlss5Dialog.this_player") })),
    h("ul", { class: "small" },
      h("li", {}, tr("ui.dlss5Dialog.in_the_game_choose_dlss_as")),
      h("li", {}, tr("ui.dlss5Dialog.with_the_player_s_mods_set")),
      h("li", {}, tr("ui.dlss5Dialog.nr_needs_streamline_note")),
      h("li", {}, tr("ui.dlss5Dialog.untested_with_this_layer_if_the"))),
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.dlss5Dialog.close"), closeModal, "b primary")));
}

// ---------- settings profiles: presets, imports, DLSS 5 and ReShade ----------
const KEY_LABELS: [string, string][] = [["upscaler", tr("ui.keyValues.upscaler")], ["upscaler_mode", tr("ui.keyValues.mode")], ["frame_rate", tr("ui.common.fps_cap")], ["frame_generation", tr("ui.common.frame_gen")], ["ray_reconstruction", tr("ui.keyValues.rr")], ["draw_scale", tr("ui.keyValues.draw")], ["texture_detail", tr("ui.keyValues.textures")]];
/** A short line of a settings file's main values. */
function keyValues(values: Record<string, string>): string {
  const parts = KEY_LABELS.filter(([k]) => values[k]).map(([k, l]) => `${l} ${values[k]}`);
  const rest = Object.keys(values).length - parts.length;
  return [...parts, rest > 0 ? tr("ui.keyValues.more", { rest: rest }) : ""].filter(Boolean).join(" · ") || tr("ui.keyValues.all_defaults");
}

/** DLSS 5 with ReShade, as one choice: "off", "install" (the install's ReShade setup) or a
 *  ReShade profile's id; "" = not chosen here. Older "dlss5" on/off counts as install/off. */
function pickOf(reshade: string | undefined, dlss5: string | undefined): string {
  if (reshade === "none") return "install";
  if (reshade) return reshade;
  return dlss5 === "on" ? "install" : dlss5 === "off" ? "off" : "";
}
function pickLabel(v: string): string {
  if (!v || v === "off") return tr("ui.pickLabel.off");
  if (v === "install") return tr("ui.pickLabel.on_the_install_s_reshade_setup");
  return tr("ui.pickLabel.on", { v0: S.reshadeProfiles?.find((r) => r.id === v)?.name ?? tr("ui.pickLabel.missing", { id: v }) });
}
/** The choices of a DLSS 5 / ReShade select, after its first ("not chosen here") entry. */
const pickChoices = (): [string, string][] => [["off", tr("ui.pickChoices.off")], ["install", pickLabel("install")], ...(S.reshadeProfiles ?? []).map((r) => [r.id, pickLabel(r.id)] as [string, string])];
const profilePick = (p: Profile | undefined) => pickOf(p?.reshade, p?.options?.dlss5);

/** What a settings profile brings besides its settings.ini values. */
function profileBrings(p: Profile | undefined): string {
  if (!p) return "";
  const pick = profilePick(p);
  return pick && pick !== "off" ? tr("ui.profileBrings.dlss_5", { v0: pickLabel(pick) }) : "";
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
  const consoleName: Record<string, string> = { ...consoleProfileNames(), "series-x": tr("ui.profileLinks.series_x"), "series-s": tr("ui.profileLinks.series_s") };
  const setCount = others.filter((o) => profile.options?.[o.key]).length;
  const ver = layerVersion(inst?.id);
  const cNote = consoleNote(inst?.kind, ver, profile.options?.console || inst?.console || "", profile.values);
  return h("div", { class: "panel quick-host", id: "profile-links" },
    profile.about ? h("p", { class: "muted small", style: "margin-top:0" }, profile.about) : null,
    h("div", { class: "quick" },
      h("label", { class: "q" }, h("span", { class: "ql" }, tr("ui.profileLinks.dlss_5_reshade")),
        sel("pl-reshade", profilePick(profile) === "off" ? "" : profilePick(profile), [["", tr("ui.profileLinks.off_default")], ...pickChoices().slice(1)], (v) => {
          const o = { ...(profile.options ?? {}) };
          delete o.dlss5;
          return run(() => save({ reshade: v, options: o }));
        }),
        h("span", { class: "muted small" }, tr("ui.profileLinks.a_player_s_own_choice_wins"))),
      h("label", { class: "q" }, h("span", { class: "ql" }, tr("ui.profileLinks.console")),
        sel("pl-console", profile.options?.console ?? "", [["", tr("ui.profileLinks.not_set_the_install_s", { v0: consoleName[inst?.console ?? ""] ?? tr("ui.profileLinks.layer_default") })], ["series-x", tr("ui.profileLinks.series_x")], ["series-s", tr("ui.profileLinks.series_s")]], (v) => setOpt("console", v)),
        h("span", { class: "muted small" }, [tr("ui.profileLinks.a_player_s_own_console_wins"), cNote].filter(Boolean).join(" "))),
      presetsFor(inst?.id).length ? h("label", { class: "q" }, h("span", { class: "ql" }, tr("ui.quality.presets")),
        qualityRow(presetsFor(inst?.id), profile.values, profile.values, `profile.${profile.id}`, (next) => save({ values: next })),
        h("span", { class: "muted small" }, tr("ui.quality.for_profile"))) : null),
    others.length ? fold("profile-launch-options", { class: "more-opts", id: "pl-more" },
      tr("ui.profileLinks.launch_options", { v0: setCount ? tr("ui.profileLinks.set", { setCount: setCount }) : "" }),
      h("div", { class: "quick" }, ...groupedOptions(others, (o) => h("label", { class: "q" }, h("span", { class: "ql" }, o.label),
        optControl(o, profile.options?.[o.key] ?? "", tr("ui.profileLinks.not_set_the_install_s_2"), kind?.label ?? "", ver, (v) => setOpt(o.key, v), `pl-opt-${o.key}`)), "profile", (kids) => h("div", { class: "quick" }, ...kids)))) : null,
    h("p", { class: "muted small", style: "margin-bottom:0" }, tr("ui.profileLinks.order_at_play_the_layer_s")));
}

async function presetDialog() {
  const presets: Preset[] = await api.profilePresets();
  modal(h("h2", {}, tr("ui.presetDialog.new_profile_from_a_preset")),
    h("p", { class: "small" }, tr("ui.presetDialog.starting_points_each_makes_a_new")),
    ...presets.map((pr) => h("div", { class: "panel", "data-preset": pr.id },
      h("div", { class: "row" }, h("b", {}, pr.name), h("span", { class: "spacer" }),
        btn(tr("ui.presetDialog.make_this_profile"), async () => {
          const n = await askText(tr("ui.presetDialog.profile_name"), pr.name);
          if (!n) return;
          const p = await api.profileFromPreset(pr.id, n);
          settingsTarget = { kind: "profile", id: p.id };
          closeModal();
          await refresh();
          return tr("ui.presetDialog.profile_made", { name: p.name });
        }, "b small")),
      h("div", { class: "small" }, pr.about),
      h("div", { class: "muted small" }, [keyValues(pr.values), pr.options.dlss5 ? tr("ui.presetDialog.dlss_5", { dlss5: pr.options.dlss5 }) : ""].filter(Boolean).join(" · ")))),
    // The quality presets (Max FPS … Quality, PS5 Pro), for the layer the editor shows.
    ...presetsFor(settingsInstall || S.config.defaultInstall).map((q) => {
      const values = { ...q.settings, ...(gpu?.vendor === "nvidia" ? q.settingsNvidia : q.settingsOther) };
      return h("div", { class: "panel", "data-preset": `quality-${q.id}` },
        h("div", { class: "row" }, h("b", {}, q.label), h("span", { class: "spacer" }),
          btn(tr("ui.presetDialog.make_this_profile"), async () => {
            const n = await askText(tr("ui.presetDialog.profile_name"), q.label);
            if (!n) return;
            const p = await api.saveProfile({ version: 1, id: "", name: n, values, about: q.about }, false);
            settingsTarget = { kind: "profile", id: p.id };
            closeModal();
            await refresh();
            return tr("ui.presetDialog.profile_made", { name: p.name });
          }, "b small")),
        h("div", { class: "small" }, q.about),
        h("div", { class: "muted small" }, tr("ui.presetDialog.quality_values", { n: Object.keys(values).length })));
    }),
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.presetDialog.close"), closeModal)));
}

async function importIniDialog(extra?: string) {
  modal(h("h2", {}, tr("ui.importIniDialog.import_profiles_from_other_installs")), h("p", { class: "muted" }, tr("ui.importIniDialog.looking_for_settings_ini_files")));
  const found = await api.findSettingsFiles(extra);
  const picked = new Map<string, string>();
  const rows = found.map((f) => {
    const name = h("input", { value: f.folder.split(/[\\/]/).filter((x) => !/^(data|portable)$/i.test(x)).pop() ?? tr("ui.importIniDialog.imported"), oninput: () => { if (picked.has(f.path)) picked.set(f.path, name.value); } }) as HTMLInputElement;
    const tick = h("input", { type: "checkbox", onchange: (e: Event) => { if ((e.target as HTMLInputElement).checked) picked.set(f.path, name.value); else picked.delete(f.path); } });
    return h("tr", { "data-ini": f.path },
      h("td", {}, tick),
      h("td", { class: "small", title: f.path }, f.folder),
      h("td", { class: "small muted" }, f.modified ? new Date(f.modified * 1000).toLocaleDateString() : ""),
      h("td", { class: "small" }, keyValues(f.values)),
      h("td", {}, name));
  });
  modal(h("h2", {}, tr("ui.importIniDialog.import_profiles_from_other_installs")),
    h("p", { class: "small" }, tr("ui.importIniDialog.the_settings_ini_files_other_installs")),
    found.length
      ? h("table", { class: "tbl", id: "ini-table" }, h("tr", {}, h("th", {}), h("th", {}, tr("ui.importIniDialog.folder")), h("th", {}, tr("ui.importIniDialog.changed")), h("th", {}, tr("ui.importIniDialog.values_set")), h("th", {}, tr("ui.importIniDialog.profile_name"))), ...rows)
      : h("p", { class: "muted" }, tr("ui.importIniDialog.none_found_here_pick_a_folder")),
    h("div", { class: "row" },
      btn(tr("ui.importIniDialog.look_in_another_folder"), async () => { const f = await pickFolder(); if (f) await importIniDialog(f); }),
      h("span", { class: "spacer" }), btn(tr("ui.importIniDialog.cancel"), closeModal),
      btn(tr("ui.importIniDialog.make_profiles"), async () => {
        if (!picked.size) return tr("ui.importIniDialog.tick_at_least_one");
        for (const [path, name] of picked) await api.importProfile(name || tr("ui.importIniDialog.imported"), path);
        closeModal();
        await refresh();
        return tr("ui.importIniDialog.profile_made", { size: picked.size });
      }, "b primary", { id: "ini-make" })));
}

function newReshadeDialog() {
  const cur = current();
  const name = h("input", { placeholder: tr("ui.newReshadeDialog.name"), value: tr("ui.newReshadeDialog.default_name") }) as HTMLInputElement;
  const done = async (v: ReshadeProfile) => { settingsTarget = { kind: "reshade", id: v.id }; view = "settings"; closeModal(); await refresh(); return tr("ui.newReshadeDialog.reshade_profile_made", { name: v.name }); };
  modal(h("h2", {}, tr("ui.newReshadeDialog.new_reshade_profile")),
    h("p", { class: "small" }, tr("ui.newReshadeDialog.about")),
    field(tr("ui.newReshadeDialog.name"), name),
    h("div", { class: "qcol", style: "gap:8px" },
      cur ? btn(tr("ui.newReshadeDialog.copy_the_dlss_5_setup_plays", { name: cur.player.name }), async () => done(await api.reshadeFromDlss5(cur.player.id, name.value)), "b", { id: "rs-from-dlss5" }) : null,
      btn(tr("ui.newReshadeDialog.import_a_reshade_folder_one_with"), async () => { const f = await pickFolder(); if (f) return done(await api.reshadeCreate(name.value, f)); }, "b"),
      btn(tr("ui.newReshadeDialog.import_a_zip_an_exported_profile"), async () => { const f = await pickFile(undefined, ["zip"]); if (f) return done(await api.reshadeCreate(name.value, f)); }, "b"),
      btn(tr("ui.newReshadeDialog.start_empty_the_add_on_s"), async () => done(await api.reshadeCreate(name.value)), "b", { id: "rs-empty" })),
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.newReshadeDialog.cancel"), closeModal)));
  name.focus();
}

function reshadeEditor(el: HTMLElement, id: string) {
  const r = S.reshadeProfiles?.find((x) => x.id === id);
  if (!r) { el.append(h("p", { class: "muted" }, tr("ui.reshadeEditor.not_found"))); return; }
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
  const style: Record<string, string> = { "0": tr("ui.reshadeEditor.model_a"), "1": tr("ui.reshadeEditor.model_b") };
  el.append(h("div", { class: "row", style: "margin:10px 0" },
    h("h3", { style: "margin:0" }, tr("ui.reshadeEditor.reshade_profile", { name: r.name })), h("span", { class: "spacer" }),
    btn(tr("ui.reshadeEditor.rename"), async () => { const n = await askText(tr("ui.reshadeEditor.name"), r.name, tr("ui.reshadeEditor.rename")); if (n) { await api.reshadeRename(id, n); await refresh(); } }),
    btn(tr("ui.reshadeEditor.duplicate"), async () => { const n = await askText(tr("ui.reshadeEditor.name_of_the_copy"), copyOf(r.name), tr("ui.reshadeEditor.duplicate")); if (n) { const c = await api.reshadeDuplicate(id, n); settingsTarget = { kind: "reshade", id: c.id }; await refresh(); } }, "b", { id: "rs-duplicate" }),
    btn(tr("ui.reshadeEditor.export"), async () => { const to = await pickSave({ defaultPath: `${r.id}.zip`, filters: [{ name: "zip", extensions: ["zip"] }] }); if (to) { await api.reshadeExport(id, to); return tr("ui.reshadeEditor.saved", { to: to }); } }),
    btn(tr("ui.reshadeEditor.remove"), async () => { if (await ask(tr("ui.reshadeEditor.move_the_reshade_profile_to_to", { name: r.name, v1: usedBy.length ? tr("ui.reshadeEditor.use_it", { v0: usedBy.join(", ") }) : "" }))) { await api.reshadeRemove(id); settingsTarget = null; await refresh(); } }, "b danger")),
    h("p", { class: "muted small" }, r.about),
    h("div", { class: "panel", id: "rs-summary" },
      h("div", { class: "small" }, tr("ui.reshadeEditor.dlss_5_add_on_strength_style", { v0: r.strength || tr("ui.reshadeEditor.default_1"), v1: style[r.style] ?? (r.style || tr("ui.badge.default")) })),
      h("div", { class: "small" }, tr("ui.reshadeEditor.shader_file_texture_used_by", { shaders: r.shaders, textures: r.textures, v4: usedBy.length ? usedBy.join(", ") : tr("ui.reshadeEditor.no_settings_profile_yet") })),
      h("div", { class: "muted small" }, r.dir)),
    h("h3", {}, tr("ui.reshadeEditor.preset")),
    h("div", { class: "row" },
      r.presets.length
        ? h("select", { id: "rs-preset", onchange: (e: Event) => run(async () => { await api.reshadeSetPreset(id, (e.target as HTMLSelectElement).value); await refresh(); }) },
          ...(r.presets.includes(r.preset) ? [] : [h("option", { value: "", selected: true }, r.preset || tr("ui.reshadeEditor.none_yet"))]),
          ...r.presets.map((p) => h("option", { value: p, selected: p === r.preset }, p)))
        : h("span", { class: "muted small" }, tr("ui.reshadeEditor.none_yet_reshade_makes_reshadepreset_ini")),
      btn(tr("ui.reshadeEditor.import_a_preset"), add("preset", ["ini"]))),
    h("label", { class: "check", style: "margin-top:8px" },
      h("input", { type: "checkbox", id: "rs-fast", checked: r.fastStart, onchange: (e: Event) => run(async () => { await api.reshadeSetFastStart(id, (e.target as HTMLInputElement).checked); await refresh(); }) }),
      h("span", {}, tr("ui.reshadeEditor.load_only_the_preset_s_effects"))),
    h("p", { class: "muted small" }, tr("ui.reshadeEditor.load_only_preset_about")),
    h("h3", {}, tr("ui.reshadeEditor.shaders_and_textures")),
    h("p", { class: "small" }, tr("ui.reshadeEditor.third_party_shaders_fx_fxh_and")),
    h("div", { class: "row" },
      btn(tr("ui.reshadeEditor.add_shaders"), add("shaders", ["fx", "fxh", "zip"]), "b", { id: "rs-add-shaders" }),
      btn(tr("ui.reshadeEditor.add_a_shader_folder"), addFolder("shaders")),
      btn(tr("ui.reshadeEditor.add_textures"), add("textures")),
      btn(tr("ui.reshadeEditor.open_folder"), open(id, ""), "b", { id: "rs-open" }),
      btn(tr("ui.reshadeEditor.shaders"), open(id, "shaders"), "b small"),
      btn(tr("ui.reshadeEditor.textures"), open(id, "textures"), "b small")),
    h("h3", {}, tr("ui.reshadeEditor.add_ons")),
    h("p", { class: "small" }, tr("ui.reshadeEditor.reshade_add_ons_addon64_this_profile")),
    h("div", { id: "rs-addons" }, ...(r.addons.length ? r.addons.map((a) => h("label", { class: "check", "data-addon": a.name },
      h("input", { type: "checkbox", checked: a.on, onchange: (e: Event) => run(async () => { await api.reshadeSetAddon(id, a.name, (e.target as HTMLInputElement).checked); await refresh(); }) }),
      h("span", {}, a.name), a.managed ? h("span", { class: "muted small" }, tr("ui.reshadeEditor.from_the_install")) : null))
      : [h("p", { class: "muted small" }, tr("ui.reshadeEditor.none_yet_the_install_s_add"))])),
    h("div", { class: "row" },
      btn(tr("ui.reshadeEditor.add_add_ons"), add("addons", ["addon64", "addon", "zip"]), "b", { id: "rs-add-addons" }),
      btn(tr("ui.reshadeEditor.open_add_ons_folder"), open(id, "addons"), "b small")));
}

// ---------- tools ----------
function viewTools(m: HTMLElement) {
  const cur = current();
  const inst = installOf(cur?.player);
  const kind = inst ? S.kindDefs?.[inst.kind] : undefined;
  m.append(h("h2", {}, tr("ui.tools.tools")), h("p", { class: "muted" }, tr("ui.tools.layer_and_player", { layer: inst?.name ?? tr("ui.common.none"), player: cur?.player.name ?? tr("ui.common.none") })));
  const go = (t: string) => () => startRun(() => api.tool(t, cur?.player.id));
  const dis = !!S.running || !inst || !cur;
  const modes = Object.keys(kind?.prepareModes ?? {});
  const MODE: Record<string, [string, string]> = {
    full: [tr("ui.tools.full"), tr("ui.tools.every_shader_and_its_pipelines_pipelines")],
    balanced: [tr("ui.tools.balanced"), tr("ui.tools.shaders_and_the_pipelines_that_are")],
    fast: [tr("ui.tools.fast"), tr("ui.tools.shaders_only_pipelines_are_made_while")],
  };
  m.append(h("div", { class: "panel" },
    h("div", { class: "row" }, btn(tr("ui.tools.warm_preload_pipelines"), go("preload"), "b", { disabled: dis }), h("span", { class: "muted small" }, tr("ui.tools.larp_exits_by_itself_vodka_is"))),
    kind?.translate ? h("div", { class: "row", style: "margin-top:8px", id: "prepare" }, h("span", {}, tr("ui.tools.prepare_shaders")),
      ...(modes.length ? modes : ["full"]).map((md) => btn(MODE[md]?.[0] ?? md, go(modes.length ? `translate:${md}` : "translate"), "b", { disabled: dis, title: MODE[md]?.[1] ?? "" })),
      h("span", { class: "muted small" }, tr("ui.tools.full_is_what_every_version_knows"))) : null,
    h("div", { class: "row", style: "margin-top:8px" }, btn(tr("ui.tools.show_active_paths"), go("config"), "b", { disabled: dis }),
      btn(tr("ui.tools.mods"), () => cur && modsDialog(cur.player.id), "b", { disabled: !cur || !kind?.mods }),
      btn(tr("ui.tools.dlss_5"), () => cur && dlss5Dialog(cur.player.id), "b", { disabled: !cur || !kind?.mods, id: "open-dlss5" })),
    h("div", { class: "row", style: "margin-top:8px" },
      btn(tr("ui.tools.open_data_folder"), () => cur && api.open(cur.dataDir), "b", { disabled: !cur }),
      btn(tr("ui.tools.open_cache_folder"), () => inst && api.open(inst.cacheDir), "b", { disabled: !inst }),
      btn(tr("ui.tools.open_launcher_logs"), () => api.open(`${S.root}\\logs`)))));

  // PC checks, each on its own or all together.
  const checks = h("div", { id: "checks" });
  const drawChecks = () => checks.replaceChildren(...checkInfos.map((c) => {
    const r = checkResults[c.id];
    return h("div", { class: "checkline", "data-check-line": c.id },
      r ? checkRow(r, inst?.id, drawChecks) : h("div", { class: "row" }, h("span", { class: "muted" }, "·"), h("b", {}, c.title), c.admin ? h("span", { class: "badge" }, tr("ui.checkRow.admin_badge")) : null, h("span", { class: "spacer" })),
      h("div", { class: "row" }, h("span", { class: "muted small", style: "flex:1" }, c.about),
        btn(tr("ui.tools.run"), async () => {
          const res = await api.checks([c.id], inst?.id);
          if (res[0]) checkResults[c.id] = res[0];
          else return tr("ui.tools.nothing_to_check_on_this_pc", { title: c.title });
          drawChecks();
        }, "b", { "data-run": c.id })));
  }));
  m.append(h("h3", {}, tr("ui.tools.pc_checks")), h("div", { class: "panel" },
    h("div", { class: "row" }, h("span", { class: "muted small", style: "flex:1" }, tr("ui.tools.the_usual_causes_of_crashes_and")),
      btn(tr("ui.tools.run_all"), async () => {
        checks.replaceChildren(h("div", { class: "spinner" }));
        const res = await api.checks([], inst?.id);
        for (const c of res) checkResults[c.id] = c;
        drawChecks();
      }, "b primary", { id: "run-all-checks" })), checks));
  if (checkInfos.length) drawChecks();
  else void api.checkList().then((l) => { checkInfos = l; drawChecks(); });

  // Install files.
  m.append(h("h3", {}, tr("ui.libs.title")), libs.toolsPanel());
  const files = h("div", { id: "files" }, filesResult && inst && filesResult.installName === inst.name ? fileRows(filesResult, exeFolder(inst)) : null);
  m.append(h("h3", {}, tr("ui.tools.install_files")), h("div", { class: "panel" },
    h("div", { class: "row" }, h("span", { class: "muted small", style: "flex:1" }, tr("ui.tools.the_game_files_the_shader_replace")),
      btn(tr("ui.tools.check_install_files"), async () => {
        files.replaceChildren(h("div", { class: "spinner" }));
        filesResult = await api.installFiles(inst?.id);
        files.replaceChildren(fileRows(filesResult, exeFolder(inst!), recheck));
      }, "b primary", { disabled: !inst, id: "check-files" })), files));
  const recheck = () => (document.getElementById("check-files") as HTMLButtonElement | null)?.click();
  if (files.firstChild && filesResult) files.replaceChildren(fileRows(filesResult, exeFolder(inst!), recheck));

  // Downloads: the scripts in the scripts folder, read each time.
  const dl = h("div", { id: "downloads" }, h("div", { class: "spinner" }));
  m.append(h("h3", {}, tr("ui.downloads.title")), h("div", { class: "panel" },
    h("p", { class: "muted small" }, tr("ui.downloads.about")), dl));
  void api.listScripts().then((v) => {
    const folder = inst ? exeFolder(inst) : null;
    dl.replaceChildren(
      ...(v.scripts.length ? v.scripts.map((s) => h("div", { class: "checkline", "data-script": s.file },
        h("div", { class: "row" }, h("b", {}, s.file), h("span", { class: "spacer" }),
          btn(tr("ui.downloads.run"), () => runScript(s.file, s.takesFolder && folder ? [folder] : [], recheck), "b", { "data-run-script": s.file })),
        s.about ? h("div", { class: "small" }, s.about) : null,
        s.takesFolder ? h("div", { class: "muted small" }, folder ? tr("ui.downloads.for_layer", { layer: inst!.name, folder }) : tr("ui.downloads.asks_for_folder")) : null))
        : [h("p", { class: "muted" }, tr("ui.downloads.none", { dir: v.dir }))]),
      h("div", { class: "row", style: "margin-top:8px" }, btn(tr("ui.fileRows.open_scripts_folder"), () => api.open(v.dir))));
  }).catch((x) => dl.replaceChildren(h("p", { class: "bad" }, String(x))));

  // NVIDIA's shader cache, by program: clear one layer's files and keep another's.
  const dx = h("div", { id: "dxcache" });
  const showDx = async () => {
    dx.replaceChildren(h("div", { class: "spinner" }));
    const v = await api.dxcacheView();
    if (!v.groups.length) { dx.replaceChildren(h("p", { class: "muted" }, tr("ui.dxcache.none", { dir: v.dir }))); return; }
    const picks = new Set<string>();
    const move = btn(tr("ui.dxcache.move"), async () => {
      const chosen = v.groups.filter((g) => picks.has(g.prefix));
      const n = chosen.reduce((a, g) => a + g.files, 0);
      const size = kb(chosen.reduce((a, g) => a + g.bytes, 0));
      const groups = chosen.map((g) => g.installs.length ? g.installs.join(", ") : g.prefix).join("; ");
      if (!await ask(tr("ui.dxcache.confirm", { n: String(n), size, groups }), tr("ui.dxcache.move"))) return;
      try { toast(await api.dxcacheClear([...picks])); } catch (e) { toast(String(e), true); }
      await showDx();
    }, "b", { id: "dxcache-move", disabled: true });
    dx.replaceChildren(...v.groups.map((g) => {
      const box = h("input", { type: "checkbox", "data-prefix": g.prefix }) as HTMLInputElement;
      box.onchange = () => { if (box.checked) picks.add(g.prefix); else picks.delete(g.prefix); move.toggleAttribute("disabled", picks.size === 0); };
      const who = g.installs.length ? tr("ui.dxcache.written_by", { who: g.installs.join(", ") }) : tr("ui.dxcache.unknown");
      return h("label", { class: "checkline" }, h("div", { class: "row" }, box, h("b", { class: "mono" }, g.prefix),
        h("span", { class: "small" }, tr("ui.dxcache.files", { files: String(g.files), size: kb(g.bytes), date: new Date(g.newest * 1000).toLocaleString() }))),
        h("div", { class: g.installs.length ? "small" : "muted small" }, who));
    }), h("div", { class: "row", style: "margin-top:8px" }, h("span", { class: "spacer" }), btn(tr("ui.modsDialog.open_folder"), () => api.open(v.dir)), move));
  };
  m.append(h("h3", {}, tr("ui.dxcache.title")), h("div", { class: "panel" },
    h("div", { class: "row" }, h("span", { class: "muted small", style: "flex:1" }, tr("ui.dxcache.about")),
      btn(tr("ui.dxcache.show"), () => { showDx().catch((e) => dx.replaceChildren(h("p", { class: "bad" }, String(e)))); }, "b primary", { id: "dxcache-show" })), dx));

  m.append(h("h3", {}, tr("ui.library.title")), libraryPanel());
  m.append(h("h3", {}, tr("ui.portable.title")), h("div", { class: "panel" },
    h("div", { class: "row" }, h("span", { class: "muted small", style: "flex:1" }, tr("ui.portable.tools_about")),
      btn(tr("ui.portable.open"), portableDialog, "b primary", { id: "portable-open" }))));

  // Update from a release zip already downloaded: nothing goes online.
  m.append(h("h3", {}, tr("ui.update.title")), h("div", { class: "panel" },
    h("div", { class: "row" }, h("span", { class: "muted small", style: "flex:1" }, tr("ui.update.about", { version: S.version })),
      btn(tr("ui.update.pick"), updateFromZip, "b primary", { id: "update-pick" }))));
}

async function updateFromZip() {
  const zip = await pickFile(undefined, ["zip"]);
  if (!zip) return;
  const u = await api.updateInspect(zip);
  const go = btn(tr("ui.update.apply", { version: u.version }), async () => {
    go.setAttribute("disabled", "");
    try { await api.updateApply(zip); } catch (e) { go.removeAttribute("disabled"); toast(String(e), true); }
  }, "b primary", { id: "update-apply", disabled: !u.verified || S.running != null });
  modal(h("h3", { style: "margin-top:0" }, tr("ui.update.dialog_title", { from: u.current, to: u.version })),
    h("p", { id: "update-check", class: u.verified ? "good" : "bad" }, u.verified ? tr("ui.update.verified") : tr("ui.update.not_verified")),
    u.newer ? null : h("p", { class: "warn", id: "update-older" }, tr("ui.update.not_newer", { version: u.version, current: u.current })),
    S.running ? h("p", { class: "bad" }, tr("ui.update.running")) : null,
    h("p", { class: "small" }, tr("ui.update.what_happens")),
    h("div", { class: "muted small mono" }, u.files.join(", ")),
    h("div", { class: "muted small mono" }, tr("ui.update.sha", { sha: u.exeSha256 })),
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.ask.cancel"), closeModal), go));
}

// ---------- troubleshooting ----------
function viewTrouble(m: HTMLElement) {
  m.append(h("h2", {}, tr("ui.trouble.troubleshooting")));
  const q = h("input", { placeholder: tr("ui.trouble.search_code_text") }) as HTMLInputElement;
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
    h("div", { class: "muted small" }, tr("ui.errorPanel.source_bundle_logs_and_run_them", { source: e.source })));
}

// ---------- running ----------
function viewRunning(m: HTMLElement) {
  const r = S.running;
  if (S.job) m.append(jobPanel(S.job));
  if (!r && activeJob()) return;
  if (!r && lastRun) {
    m.append(h("h2", {}, tr("ui.running.last_run")), endedPanel(lastRun), h("pre", { class: "log" }, logLines.slice(-400).join("\n")));
    return;
  }
  if (!r) {
    if (!S.job) m.append(h("p", { class: "muted" }, tr("ui.running.nothing_running")));
    return;
  }
  m.append(h("h2", {}, tr("ui.running.title", { mode: tr(`ui.mode.${r.mode}`), name: r.installName })),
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
    ? h("label", { class: "check", title: tr("ui.runPanel.live_log_about") },
      h("input", { type: "checkbox", id: "live-log", checked: liveOn, onchange: (e: Event) => run(() => setLive((e.target as HTMLInputElement).checked, true)) }),
      h("span", {}, tr("ui.runPanel.live_log")))
    : null;
  if ((idle && !liveOn) || readingLog) {
    return h("div", { class: "panel", id: "runpanel" },
      h("div", { class: "row" }, h("span", {}, readingLog ? tr("ui.runPanel.the_game_has_exited_reading_the") : tr("ui.runPanel.minimized_while_playing_the_launcher_is")),
        h("span", { class: "spacer" }), liveSwitch,
        readingLog ? null : btn(tr("ui.runPanel.stop"), async () => { await stopRun(false); return tr("ui.runPanel.asked_the_game_to_close"); }),
        readingLog ? null : btn(tr("ui.runPanel.force_stop"), async () => { if (await ask(tr("ui.runPanel.terminate_the_layer_now"))) await stopRun(true); }, "b danger")),
      readingLog ? h("div", { class: "spinner" }) : h("p", { class: "muted small" }, tr("ui.runPanel.no_log_or_progress_is_shown")));
  }
  const fps = S.config.showFps !== false && p?.fps ? h("span", { class: "fps", id: "fps" }, tr("ui.runPanel.fps_ms", { fps: p.fps.toFixed(0), v1: p.frameMs?.toFixed(1) ?? "?" })) : null;
  return h("div", { class: "panel", id: "runpanel" },
    h("div", { class: "row" }, h("span", { id: "elapsed" }, tr("ui.runPanel.elapsed", { v0: elapsedText() })), fps,
      p?.complete ? h("span", { class: "ok" }, r.mode === "play" ? tr("ui.runPanel.pipelines_loaded") : tr("ui.runPanel.all_queued_pipelines_made"))
        : left !== null ? h("span", {}, tr("ui.runPanel.pipelines_left", { left: left })) : null,
      !p?.complete && p?.rate ? h("span", { class: "muted" }, tr("ui.runPanel.rate", { rate: p.rate.toFixed(0) })) : null,
      !p?.complete && p?.etaSecs ? h("span", {}, tr("ui.runPanel.eta", { v0: mins(p.etaSecs) })) : null,
      h("span", { class: "spacer" }), liveSwitch,
      btn(tr("ui.runPanel.stop"), async () => { await stopRun(false); return tr("ui.runPanel.asked_the_game_to_close_if"); }),
      btn(tr("ui.runPanel.force_stop"), async () => { if (await ask(tr("ui.runPanel.terminate_the_layer_now_work_already"))) await stopRun(true); }, "b danger")),
    frac !== null ? h("div", { class: "bar", style: "margin-top:8px" }, h("div", { style: `width:${(frac * 100).toFixed(1)}%` })) : null,
    r.mode === "play" && !liveOn ? h("p", { class: "muted small", id: "live-off" }, tr("ui.runPanel.live_log_off_the_game_s")) : null,
    r.mode !== "play" ? h("p", { class: "muted small" }, tr("ui.runPanel.the_first_minutes_are_slow_the")) : null);
}

/** Elapsed time counted here from the last update, so the back end needn't send one every second. */
let progressAt = 0;
function elapsedText() {
  const base = progress?.elapsedSecs ?? 0;
  const s = base + (progress ? Math.floor((Date.now() - progressAt) / 1000) : 0);
  return s >= 3600 ? mins(s) : tr("ui.mins.min", { n: Math.floor(s / 60) });
}
setInterval(() => {
  if (view !== "running" || !S?.running || document.hidden || idle) return;
  const el = document.getElementById("elapsed");
  const t = tr("ui.common.elapsed", { v0: elapsedText() });
  if (el && el.textContent !== t) el.textContent = t;
}, 10000);

/** The run's frame rate and what held it back. */
function perfPanel(p: Perf) {
  const stat = (label: string, v: number) => h("div", { class: "stat" }, h("div", { class: "stat-v" }, v.toFixed(0)), h("div", { class: "muted small" }, label));
  const pct = (v: number) => ({ pct: v.toFixed(0) });
  const shares = p.bound === "unknown" ? "" : [p.gpuShare >= 1 && tr("ui.perf.share_gpu", pct(p.gpuShare)), p.cpuShare >= 1 && tr("ui.perf.share_cpu", pct(p.cpuShare)), p.cappedShare >= 1 && tr("ui.perf.share_capped", pct(p.cappedShare))].filter(Boolean).join(" · ");
  return h("div", { class: "panel", id: "perf" },
    h("h3", { style: "margin-top:0" }, tr("ui.perf.title")),
    h("div", { class: "stats" }, stat(tr("ui.perf.avg"), p.avgFps), stat(tr("ui.perf.median"), p.medianFps), stat(tr("ui.perf.low1"), p.low1Fps)),
    h("p", { id: "perf-bound" }, h("b", {}, tr(`ui.perf.bound.${p.bound}`)), p.gpuBusy != null ? ` · ${tr("ui.perf.gpu_busy", { pct: p.gpuBusy.toFixed(0) })}` : "", shares ? h("div", { class: "muted small" }, shares) : null),
    h("p", { class: "muted small" }, tr("ui.perf.about", { frames: p.frames, mins: mins(Math.round(p.secs)) })));
}

function endedPanel(e: RunEnded) {
  const player = S.players.find((c) => c.player.id === e.playerId)?.player;
  const panel = h("div", {},
    h("div", { class: "panel" }, h("p", {}, e.summary), e.shaderSummary ? h("p", { id: "shader-summary" }, e.shaderSummary) : null,
      ...(e.notes ?? []).map((n) => h("p", { class: "warn small" }, `⚠ ${n}`))),
    e.perf ? perfPanel(e.perf) : null,
    e.perf ? h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.details.open"), () => detailsDialog(e.log), "b", { id: "perf-details" })) : null,
    h("div", { class: "panel" },
      h("p", { class: "muted small" }, tr("ui.endedPanel.exit_code", { v0: e.code ?? "?", v1: e.code != null && e.code < 0 ? ` (0x${(e.code >>> 0).toString(16).toUpperCase()})` : "" })), btn(tr("ui.endedPanel.open_log"), () => api.open(e.log))),
    ...e.errors.map(errorPanel),
    e.crash ? h("div", { class: "panel", id: "crash" }, h("h3", { style: "margin-top:0" }, tr("ui.endedPanel.the_layer_s_crash_record")), h("pre", { class: "log small" }, e.crash),
      h("p", { class: "muted small" }, tr("ui.endedPanel.from_crashes_log_in_the_player"))) : null);
  if (e.settingsChanges.length && player) {
    const box = h("div", { class: "panel" }, h("h3", { style: "margin-top:0" }, tr("ui.endedPanel.settings_changed_in_game")));
    for (const c of e.settingsChanges) {
      const row = h("div", { class: "row" }, h("b", {}, c.key), h("span", { class: "muted" }, `${c.before ?? tr("ui.endedPanel.none")} → ${c.after ?? tr("ui.endedPanel.none")}`), h("span", { class: "spacer" }));
      const done = (label: string) => row.replaceChildren(h("span", { class: "ok" }, `${c.key}: ${label}`));
      row.append(
        btn(tr("ui.endedPanel.keep_for_this_player"), async () => { await api.resolveSetting(player.id, c.key, c.after, "keep"); done(tr("ui.endedPanel.kept_for_the_player")); }),
        btn(tr("ui.endedPanel.save_to_profile"), async () => { await api.resolveSetting(player.id, c.key, c.after, "profile"); done(tr("ui.endedPanel.saved_to_the_profile")); }),
        btn(tr("ui.endedPanel.discard"), async () => { await api.resolveSetting(player.id, c.key, c.after, "discard"); done(tr("ui.endedPanel.discarded")); }));
      box.append(row);
    }
    panel.append(box);
  }
  return panel;
}

// ---------- events ----------
void listen("layer-caps", () => { if (S) void refresh(); });
void listen<{ file: string; code: number | null }>("script-ended", (ev) => {
  const { file, code } = ev.payload;
  toast(code === 0 ? tr("ui.script.ended_ok", { file }) : tr("ui.script.ended", { file, code: code ?? "?" }), code !== 0);
  for (const f of scriptDone[file]?.splice(0) ?? []) void run(f);
});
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
  // A preparation's steps are told by its own panel.
  if (!activeJob()) toast(lastRun.summary, (lastRun.code ?? 0) !== 0 && lastRun.mode !== "reference");
});
void listen<PrepareJob>("prepare", async (ev) => {
  const j = (S.job = ev.payload);
  if (j.ok !== null) toast(j.ok ? tr("ui.prepare.finished", { name: j.installName }) : tr("ui.prepare.not_finished", { name: j.installName }), !j.ok);
  // A step of the layer starts or ends: the rest of the page follows.
  await refresh();
});

document.addEventListener("keydown", (e) => { if (e.key === "Escape") closeModal(); });

libs.init({
  h, btn, ask, modal, closeModal, runScript, pickFolder, pickFiles, open: api.open, size: kb,
  reload: async (layer) => { if (layer) await Promise.all([refresh(), loadLayerInfo(layer)]); else await refresh(); },
});

void refresh().catch((e) => toast(String(e), true));

// Coming back to the window refreshes the player cards (another PC may have synced), but never
// a screen with a form on it: that would throw away what was typed or picked.
window.addEventListener("focus", () => {
  if (picking || view !== "players" || document.querySelector(".modal-bg")) return;
  void run(refresh);
});
