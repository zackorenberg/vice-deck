import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, type AppView, type Check, checked, type CheckInfo, type ConsoleProfile, type Detected, type FileResult, type Found, type FoundFlag, type GlobalVar, type GpuSummary, type Install, type InstallFiles, type InstallView, type KeyInfo, type Kind, type LaunchOption, type LayerPage, type Perf, type Player, type PlayerCard, type PreloadMode, type PrepareJob, type PrepareStatus, type Profile, type Progress, type QualityPreset, type RunEnded, type Schema } from "./api";
import { afterAddInstall, CLS, detailsDialog, exeFolder, ICON, scriptArgs } from "./details";
import { fileLine, filesTable, fromWords } from "./files";
import { t as tr } from "./i18n";
import { importZip } from "./layerzip";
import * as libs from "./libraries";
import { dlss5Dialog, modsDialog } from "./mods";
import { importIniDialog, newReshadeDialog, pickChoices, pickLabel, pickOf, presetDialog, profileBrings, profileLinks, profilePick, reshadeEditor } from "./profiles";
import { openArchive, playFlow, shareFlow, syncLabel, syncPanel, syncSection, viewSync, when } from "./saves";
import { commandDialog, fromText, startPreview } from "./startcmd";
import { errorPanel, viewTools, viewTrouble } from "./tools";
import { typeFilesPanel } from "./typefiles";
import { cmdVars } from "./cmdvars";
import { type Change, changeLines, changesTable, differs } from "./changes";
import { type Applied, joined, looksLike, parts, presetKeys, presetValues, type Values, withoutPreset, withPreset } from "./presets";
import { ask, askText, btn, closeModal, copyOf, field, fold, form, formSaved, h, kb, type Kid, mins, modal, openFolds, pathInput, pct, pickFile, pickFiles, pickFolder, picking, run, runScript, scriptDone, toast } from "./ui";

type View = "players" | "settings" | "installs" | "paths" | "tools" | "trouble" | "running";
export let view: View = "players";
export let S: AppView;
let lastRun: RunEnded | null = null;
let progress: Progress | null = null;
const logLines: string[] = [];
export let settingsTarget: { kind: "profile"; id: string } | { kind: "player"; id: string } | { kind: "reshade"; id: string } | null = null;
export let settingsInstall = "";
let settingsSearch = "";
/** Settings: only the keys that are set somewhere. */
let settingsChanged = false;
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
export let checkInfos: CheckInfo[] = [];
export const checkResults: Record<string, Check> = {};
export let filesResult: InstallFiles | null = null;

/** For the pages in files of their own: what they may change here. */
export const setCheckInfos = (v: typeof checkInfos) => { checkInfos = v; };
export const setFilesResult = (v: typeof filesResult) => { filesResult = v; };
export const setSettingsTarget = (v: typeof settingsTarget) => { settingsTarget = v; };
export const setView = (v: typeof view) => { view = v; };

// ---------- render ----------
export async function refresh() {
  S = await api.state();
  document.documentElement.classList.toggle("light", S.config.theme === "light");
  render();
}

let restoreScroll: number | null = null;
export function render() {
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

export const current = () => S.players.find((p) => p.player.id === S.config.currentPlayer) ?? null;
export const installOf = (p: Player | undefined | null) => S.config.installs.find((i) => i.id === (p?.install || S.config.defaultInstall)) ?? null;
export const startRun = async (f: () => Promise<unknown>) => {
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

/** The current player's Play panel: the choices that matter before a run, each saved as it's
 *  changed, then the buttons. */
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
  const cNote = consoleNote(p.console || prof?.options?.console || inst?.console || "");
  const items: HTMLElement[] = [
    quick(tr("ui.playPanel.install"), sel("q-install", p.install, [["", tr("ui.playPanel.default", { v0: defInst?.name ?? tr("ui.common.none") })], ...S.config.installs.map((i) => [i.id, i.name] as [string, string])], (v) => save({ install: v }))),
    quick(tr("ui.playPanel.profile"), sel("q-profile", p.profile, [["", tr("ui.playPanel.default", { v0: S.profiles.find((x) => x.id === S.config.defaultProfile)?.name ?? tr("ui.common.none") })], ...S.profiles.map((x) => [x.id, x.name] as [string, string])], (v) => save({ profile: v })),
      h("span", {}, brings, brings && overrides ? " · " : "", overrides ? h("button", { class: "link", id: "q-own-settings", onclick: (e: Event) => {
        e.preventDefault();
        openFolds.add(`changes-player.${p.id}`);
        render();
        document.querySelector("[data-changes]")?.scrollIntoView({ block: "center" });
      } }, tr("ui.playPanel.setting_override", { overrides, name: p.name })) : null)),
    quick(tr("ui.playPanel.console"), sel("q-console", p.console, [["", prof?.options?.console ? tr("ui.playPanel.profile_s", { v0: consoleName[prof.options.console] ?? prof.options.console }) : tr("ui.playPanel.the_install_s", { v0: consoleName[inst?.console ?? ""] ?? tr("ui.playPanel.layer_default") })], ["series-x", tr("ui.playPanel.series_x")], ["series-s", tr("ui.playPanel.series_s")]], (v) => save({ console: v })), cNote || undefined),
  ];
  const presets = presetsFor(inst?.id);
  const ownValues = joined(p.overrides, p.options, p.console);
  const belowOptions = { ...inst?.options, ...prof?.options };
  const saveValues = (next: Values) => {
    const n = parts(next);
    return save({ overrides: n.settings, options: n.options, console: n.console });
  };
  if (presets.length) {
    items.push(quick(tr("ui.quality.presets"), qualityRow(presets, joined(effValues, { ...inst?.options, ...prof?.options, ...p.options }, p.console || prof?.options?.console || inst?.console), ownValues, `player.${p.id}`, inst?.id, saveValues),
      tr("ui.quality.for_player", { name: p.name })));
  }
  if (kind?.mods) {
    items.push(quick(tr("ui.playPanel.mods"), h("span", { class: "qrow" },
      sel("q-mods", p.mods, [["", tr("ui.playPanel.install_s_mods_folder")], ...(kind.mods.dirEnv ? [["player", tr("ui.playPanel.own_folder_then_the_install_s")] as [string, string]] : []), ["off", tr("ui.playPanel.none")]], (v) => save({ mods: v })),
      btn(tr("ui.playPanel.manage"), () => modsDialog(p.id), "b small"))));
  }
  const opts = optionsOf(inst);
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
  items.push(quick(tr("ui.playPanel.save_manager"), h("label", { class: "check", id: "q-save-manager" },
    h("input", { type: "checkbox", checked: !!p.copyToSaveManager, onchange: (e: Event) => run(() => save({ copyToSaveManager: (e.target as HTMLInputElement).checked })) }),
    h("span", {}, tr("ui.playPanel.copy_saves_there"))), h("span", { title: S.config.saveManagerDir }, S.config.saveManagerDir ? tr("ui.playPanel.save_manager_when") : tr("ui.playPanel.save_manager_not_set"))));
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
  // As VODKA's own launcher does: Ray Reconstruction is slow on these cards without INT8.
  const allOptions = { ...belowOptions, ...p.options }, int8 = rest.find((o) => o.key === "dlss_int8");
  const int8Hint = int8 && hasSince(int8.since, ver) && (allOptions.dlss_int8 || "off") === "off" && effValues.ray_reconstruction === "on" && /\bRTX\s*[23]0\d0/i.test(gpu?.name ?? "")
    ? h("p", { class: "small", id: "q-int8" }, tr("ui.playPanel.int8_hint", { choice: choiceLabel(int8, "auto-precision") ?? "" }), " ",
      btn(tr("ui.playPanel.int8_turn_on"), () => setOpt("dlss_int8", "auto-precision"), "b small")) : null;
  const optRow = (o: LaunchOption) => quick(o.label,
    optControl(o, p.options[o.key] ?? "", `${above(o.key)[0]} (${choiceLabel(o, above(o.key)[1]) ?? above(o.key)[1] ?? unset(o, tr("ui.playPanel.layer_default"))})`, kind?.label ?? "", ver, (v) => setOpt(o.key, v), `q-opt-${o.key}`));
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
      btn(tr("ui.command.show"), () => commandDialog(p.id), "b", { disabled: !inst, id: "show-command" }),
      btn(tr("ui.playPanel.back_up_now"), async () => { const r = await api.backupNow(p.id); await refresh(); return r; }, "b", { disabled: !!S.running }),
      btn(tr("ui.prepare.prepare"), () => inst && prepareDialog(p, inst, prepared), "b", { disabled: !!S.running || !!activeJob() || !inst, id: "prepare-open" }),
      btn(tr("ui.playPanel.play_as", { name: p.name }), () => playFlow(cur), "b primary", { disabled: !!S.running || !!activeJob() || !inst })),
    prepareStatusLine(p, inst ?? null, (s) => { prepared = s; }),
    warn.length ? h("div", { class: "warn", style: "margin:10px 0" }, ...warn.map((w) => h("div", {}, `⚠ ${w}`))) : null,
    h("div", { class: "quick" }, ...items),
    changesFold(`player.${p.id}`, p.name, ownValues, joined(prof?.values ?? {}, belowOptions, prof?.options?.console || inst?.console), inst?.id, saveValues),
    int8Hint,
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
function optionFields(inst: Install, values: Record<string, string>, defaultLabel: (o: LaunchOption) => string, version: string | null = null): HTMLElement[] {
  const k = S.kindDefs?.[inst.kind], opts = optionsOf(inst);
  if (!k || !opts.length) return [];
  // DLSS 5 is chosen with its ReShade setup on the Play panel and in settings profiles.
  const row = (o: LaunchOption) => field(o.label, optControl(o, values[o.key] ?? "", defaultLabel(o), k.label, version, (v) => { if (v) values[o.key] = v; else delete values[o.key]; }),
    h("span", { class: "muted small" }, o.about));
  return groupedOptions(opts.filter((o) => o.key !== "dlss5"), row, `form-${inst.kind}`, (kids) => h("div", {}, ...kids));
}
/** The launch options a layer has: those of its own version, unless its type was just changed on its page. */
export function optionsOf(inst: Install | null | undefined): LaunchOption[] {
  if (!inst) return [];
  const iv = S.installs.find((x) => x.install.id === inst.id && x.install.kind === inst.kind);
  return iv?.launchOptions ?? S.kindDefs?.[inst.kind]?.launchOptions ?? [];
}
/** What "not set" means for an option: the layer's default, by name when its type tells. */
export const unset = (o: LaunchOption, none = tr("ui.installForm.layer_default")) => { const v = choiceLabel(o, o.default); return v ? tr("ui.opt.default_is", { choice: v }) : none; };
const choiceLabel = (o: LaunchOption, v: string | undefined) => o.choices.find((c) => c.value === v)?.label;

/** The main graphics card, read once in the background (null when it can't be read). */
export let gpu: GpuSummary | null = null;
void api.gpuSummary().then((g) => { gpu = g; if (S && g) render(); }).catch(() => undefined);

const verOf = (s?: string | null) => (s ?? "").match(/(\d+)\.(\d+)\.(\d+)/)?.slice(1).map(Number) ?? null;
/** Whether a layer of `version` has what came in `since`; an unknown version counts as having it. */
function hasSince(since: string | undefined, version: string | null | undefined): boolean {
  const s = verOf(since), v = verOf(version);
  if (!s || !v) return true;
  for (let i = 0; i < 3; i++) if (v[i] !== s[i]) return v[i] > s[i];
  return true;
}
export const layerVersion = (installId?: string | null) => S.installs.find((x) => x.install.id === installId)?.caps?.version ?? null;

/** What changing this option costs (a slower next start, shaders translated again), or "". */
function optionWarning(o: LaunchOption): string {
  return [o.identity ? tr("ui.opt.identity_warning") : "", o.retranslates ? tr("ui.opt.retranslates_warning") : ""].filter(Boolean).join(" ");
}

const CUSTOM = "__custom__";
/** A launch option's control: its choices, a value of one's own where the option takes one, and
 *  greyed (not passed) on a layer older than the option. `onchange` gets "" for "not set here". */
export function optControl(o: LaunchOption, value: string, first: string, kindLabel: string, version: string | null, onchange: (v: string) => unknown, id?: string): HTMLElement {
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
export function groupedOptions(opts: LaunchOption[], row: (o: LaunchOption) => HTMLElement, foldName: string, wrap: (kids: HTMLElement[]) => HTMLElement): HTMLElement[] {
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
export const consoleProfileNames = (): Record<string, string> => Object.fromEntries(Object.values(S.kindDefs ?? {}).flatMap((k) => (k.consoleProfiles ?? []).map((cp) => [cp.id, cp.label])));

/** A note on the console value: one saved as PS5 Pro (now a quality preset) starts with the layer's
 *  own console, and says so. */
export function consoleNote(value: string): string {
  const name = consoleProfileNames()[value];
  return name ? tr("ui.console.now_a_preset", { label: name }) : "";
}

/** The settings keys each layer's settings list has (loaded once per layer), so a preset made for
 *  another layer sets only keys this one reads. */
const schemaKeys: Record<string, Map<string, string> | null> = {};
async function loadSchemaKeys(installId: string | undefined) {
  if (!installId || installId in schemaKeys) return;
  schemaKeys[installId] = null;
  const sc = await api.schema(installId).catch(() => null);
  if (sc) { schemaKeys[installId] = new Map(sc.keys.map((k) => [k.key, k.label])); render(); }
}

/** The quality presets for a layer: its kind's own (Max FPS … Quality), else another kind's, then
 *  PS5 Pro (its kind's own list for the layer's version, else another's). Every layer can use the
 *  settings of another kind's, but not its launch options: keys the layer's settings list doesn't
 *  have are left out, and a preset with none left is not offered. */
export function presetsFor(installId: string | undefined): QualityPreset[] {
  const inst = S.config.installs.find((i) => i.id === installId);
  const kinds = Object.values(S.kindDefs ?? {});
  const kind = inst ? S.kindDefs?.[inst.kind] : undefined;
  const ownBase = !!kind?.qualityPresets?.length, ownCp = !!kind?.consoleProfiles?.length;
  const base = ownBase ? kind!.qualityPresets! : kinds.find((k) => k.qualityPresets?.length)?.qualityPresets ?? [];
  const own = S.installs.find((v) => v.install.id === installId)?.consoleProfiles;
  const cps = own ?? (ownCp ? kind!.consoleProfiles! : kinds.find((k) => k.consoleProfiles?.length)?.consoleProfiles ?? []);
  const fromConsole: QualityPreset[] = cps.map((cp) => ({ id: cp.id, label: lowVram(cp) ? tr("ui.console.low_vram_label", { label: cp.label }) : cp.label, about: cp.about, settings: cp.settings, settingsNvidia: cp.settingsNvidia, settingsOther: {}, ...(ownCp ? { options: cp.options ?? {} } : {}) }));
  // A layer's own presets are made for it; ones borrowed from another kind keep only its keys.
  void loadSchemaKeys(installId);
  const keys = installId ? schemaKeys[installId] : null;
  const only = (m: Record<string, string>) => (keys ? Object.fromEntries(Object.entries(m).filter(([k]) => keys.has(k))) : m);
  const fit = (pr: QualityPreset) => ({ ...pr, settings: only(pr.settings), settingsNvidia: only(pr.settingsNvidia), settingsOther: only(pr.settingsOther) });
  return [...base.map((pr) => (ownBase ? pr : fit(pr))), ...fromConsole.map((pr) => (ownCp ? pr : fit(pr)))]
    .filter((pr) => Object.keys(pr.settings).length + Object.keys(pr.settingsNvidia).length > 0);
}

const presetSettings = (pr: QualityPreset) => ({ ...pr.settings, ...(gpu?.vendor === "nvidia" ? pr.settingsNvidia : pr.settingsOther) });
const appliedPreset = (undoKey: string): Applied | null => { try { return JSON.parse(localStorage.getItem(`vd.undo.${undoKey}`) ?? "null") as Applied | null; } catch { return null; } };

/** That record with what the preset wrote, which records from before 1.1.0-rc.2 don't hold. */
function recordOf(undoKey: string, presets: QualityPreset[]): Applied | null {
  const was = appliedPreset(undoKey);
  if (!was || was.set) return was;
  const pr = presets.find((x) => (was.id ? x.id === was.id : x.label === was.label));
  return pr ? { ...was, set: presetValues(pr, gpu?.vendor === "nvidia") } : null;
}
/** Keeps (or drops) the record around the change it belongs to: a change that fails leaves it as it was. */
async function withRecord(undoKey: string, record: Applied | null, change: () => Promise<unknown>) {
  const key = `vd.undo.${undoKey}`, old = localStorage.getItem(key);
  const put = (v: string | null) => (v === null ? localStorage.removeItem(key) : localStorage.setItem(key, v));
  put(record && JSON.stringify(record));
  try { await change(); } catch (e) { put(old); throw e; }
}

/** The name of a setting, or of a launch option or the console a preset sets. */
function valueLabel(k: string, installId: string | undefined): string {
  if (!k.startsWith("option:")) return schemaKeys[installId ?? ""]?.get(k) || k;
  const o = k.slice(7), inst = S.config.installs.find((i) => i.id === installId);
  return o === "console" ? tr("ui.playPanel.console") : optionsOf(inst).find((x) => x.key === o)?.label || o;
}

/** What a player has of its own, or what a preset wrote into a profile: each setting with its value
 *  before and now. `below` is what applies without them. Null when there is nothing to show. */
export function changesFold(undoKey: string, name: string, current: Values, below: Values, installId: string | undefined, write: (next: Values) => Promise<unknown>): HTMLElement | null {
  const player = undoKey.startsWith("player.");
  const presets = presetsFor(installId);
  const was = recordOf(undoKey, presets);
  const mine = new Set(presetKeys(current, was));
  const guess = was || !player ? null : looksLike(current, presets.map((pr) => ({ pr, set: presetValues(pr, gpu?.vendor === "nvidia") })));
  const keys = Object.keys(current).filter((k) => mine.has(k) || (player && !k.startsWith("option:")));
  if (!keys.length) return null;
  const before = (k: string) => (mine.has(k) ? was!.prev[k] : null) ?? below[k];
  const back = (list: string[]) => {
    const next = { ...current };
    for (const k of list) { const v = mine.has(k) ? was!.prev[k] ?? null : null; if (v === null) delete next[k]; else next[k] = v; }
    return next;
  };
  const rows: Change[] = keys.map((k) => ({
    key: k, label: valueLabel(k, installId), before: before(k), now: current[k],
    from: mine.has(k) ? tr("ui.changes.from_preset", { label: was!.label }) : guess && guess.set[k] === current[k] ? tr("ui.changes.like_preset", { label: guess.pr.label }) : tr("ui.changes.from_own"),
    back: () => write(back([k])),
  })).sort((a, b) => Number(differs(b)) - Number(differs(a)));
  const n = rows.filter(differs).length;
  return fold(`changes-${undoKey}`, { class: "more-opts", "data-changes": undoKey },
    player ? tr("ui.changes.player_title", { name, n: rows.length, differ: n }) : tr("ui.changes.profile_title", { label: was!.label, n }),
    h("p", { class: "muted small" }, player ? tr("ui.changes.player_about", { name }) : tr("ui.changes.profile_about")),
    changesTable(rows),
    h("div", { class: "row", style: "margin-top:8px" },
      mine.size ? btn(tr("ui.changes.undo_preset", { label: was!.label }), () => withRecord(undoKey, null, () => write(withoutPreset(current, was!))), "b small", { "data-undo-preset": undoKey }) : null,
      player ? btn(tr("ui.changes.clear_all"), async () => {
        if (await ask(tr("ui.changes.clear_all_ask", { n: rows.length, name }), tr("ui.changes.clear_all_yes"))) await withRecord(undoKey, null, () => write(back(keys)));
      }, "b small", { "data-clear-all": undoKey }) : null,
      player ? btn(tr("ui.changes.in_settings"), () => { settingsTarget = { kind: "player", id: undoKey.slice(7) }; settingsInstall = installId ?? settingsInstall; settingsChanged = true; view = "settings"; render(); }, "b small") : null));
}

/** Quality presets (Max FPS … Quality) for a player's own settings or a profile's. Pressing the
 *  preset in effect again unsets it: the keys it wrote get back the values they had before
 *  (kept per player/profile under `undoKey`), or are removed when there is no such record. A preset
 *  chosen over another takes the first one off, so nothing of it is left behind. */
export function qualityRow(presets: QualityPreset[], effective: Record<string, string>, current: Record<string, string>, undoKey: string, installId: string | undefined, write: (next: Record<string, string>) => Promise<unknown>): HTMLElement {
  const settingsOf = (pr: QualityPreset) => presetValues(pr, gpu?.vendor === "nvidia");
  const undo = recordOf(undoKey, presets);
  const matches = (pr: QualityPreset) => Object.entries(settingsOf(pr)).every(([k, v]) => k === "frame_generation" || k === "frame_generator" || (effective[k] ?? "default") === v);
  const unset = async (pr: QualityPreset) => {
    const was = undo && (undo.id ? undo.id === pr.id : undo.label === pr.label) ? undo : { id: pr.id, label: pr.label, prev: {}, set: settingsOf(pr) };
    await withRecord(undoKey, null, () => write(withoutPreset(current, was)));
    return tr("ui.quality.undone", { label: pr.label });
  };
  const apply = async (pr: QualityPreset) => {
    const { next, record } = withPreset(current, pr, settingsOf(pr), undo);
    openFolds.add(`changes-${undoKey}`);
    await withRecord(undoKey, record, () => write(next));
    return tr("ui.quality.applied", { label: pr.label });
  };
  return h("span", { class: "qrow wrap", "data-quality": undoKey },
    ...presets.map((pr) => {
      const on = matches(pr);
      const changes = () => changeLines(Object.entries(settingsOf(pr)).map(([k, v]) => ({ label: valueLabel(k, installId), before: effective[k], now: v })));
      return btn(pr.label, () => (on ? unset(pr) : apply(pr)), on ? "b small primary" : "b small",
        { title: on ? tr("ui.quality.press_again_to_unset", { about: pr.about }) : `${pr.about}\n\n${changes()}`, "data-preset": pr.id, "aria-pressed": on ? "true" : "false" });
    }));
}

/** What isn't chosen for a run: the name, colour, lock and sync, and deleting the player. */
function editPlayer(p: Player) {
  const d = { ...p };
  const name = h("input", { value: d.name, oninput: (e: Event) => (d.name = (e.target as HTMLInputElement).value) });
  const color = h("input", { type: "color", value: d.color, oninput: (e: Event) => (d.color = (e.target as HTMLInputElement).value) });
  const locked = h("input", { type: "checkbox", checked: d.locked, onchange: (e: Event) => (d.locked = (e.target as HTMLInputElement).checked) });
  const confirmBox = h("input", { placeholder: tr("ui.editPlayer.type_the_name_to_delete"), style: "flex:1;min-width:220px" }) as HTMLInputElement;
  modal(h("h2", {}, tr("ui.editPlayer.player", { name: p.name })), field(tr("ui.editPlayer.name"), name), field(tr("ui.editPlayer.colour"), color),
    field(tr("ui.editPlayer.locked"), h("span", { class: "check" }, locked, h("span", { class: "muted small" }, tr("ui.editPlayer.restores_need_the_player_s_name")))),
    h("p", { class: "muted small" }, tr("ui.editPlayer.rest_is_on_play")),
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.editPlayer.cancel"), closeModal), btn(tr("ui.editPlayer.save"), async () => { const r = await api.updatePlayer(d); closeModal(); await refresh(); return r || undefined; }, "b primary")),
    ...syncSection(p),
    h("h3", {}, tr("ui.editPlayer.delete")), h("p", { class: "muted small" }, tr("ui.editPlayer.moves_the_player_s_folder_saves")),
    h("div", { class: "row" }, confirmBox, btn(tr("ui.editPlayer.delete_player"), async () => { const r = await api.deletePlayer(p.id, confirmBox.value); closeModal(); await refresh(); return tr("ui.editPlayer.moved_to", { r: r }); }, "b danger")));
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
  // What the layer is started with for this player or profile: a variable wins over settings.ini.
  const start = await startPreview(target.kind === "player" ? { playerId: target.id, installId: settingsInstall } : { profileId: target.id, installId: settingsInstall }).catch(() => null);
  const setBy = new Map((start?.vars ?? []).map((v) => [v.name.toUpperCase(), v]));
  const applied = appliedPreset(`${target.kind}.${target.id}`);
  const appliedTo = applied ? presetsFor(settingsInstall).find((x) => (applied.id ? x.id === applied.id : x.label === applied.label)) : undefined;
  const presetValues: Record<string, string> = appliedTo ? presetSettings(appliedTo) : {};
  const rows: { k: KeyInfo; row: HTMLElement; changed: boolean }[] = [];
  const headings: { el: HTMLElement; section: string }[] = [];
  const nothing = h("p", { class: "muted", id: "nothing-changed" });
  const filter = () => {
    const q = settingsSearch.toLowerCase();
    const shown = new Set<string>();
    for (const { k, row, changed } of rows) {
      const on = (!settingsChanged || changed) && (!q || `${k.key} ${k.label} ${k.description}`.toLowerCase().includes(q));
      row.style.display = on ? "" : "none";
      if (on) shown.add(k.section);
    }
    for (const x of headings) x.el.style.display = shown.has(x.section) ? "" : "none";
    nothing.textContent = shown.size ? "" : settingsChanged && !q ? tr("ui.renderEditor.nothing_changed") : tr("ui.renderEditor.no_match");
  };
  const onlyChanged = h("input", { type: "checkbox", id: "only-changed", checked: settingsChanged, onchange: (e: Event) => { settingsChanged = (e.target as HTMLInputElement).checked; filter(); } });
  el.append(h("div", { class: "row", style: "margin:10px 0" },
    h("h3", { style: "margin:0" }, target.kind === "profile" ? tr("ui.renderEditor.profile", { name: profile?.name }) : tr("ui.renderEditor.overrides", { name: player?.name, v1: profile ? tr("ui.renderEditor.on_profile", { name: profile.name }) : tr("ui.renderEditor.no_profile_chosen") })),
    h("span", { class: "spacer" }),
    h("label", { class: "check", title: tr("ui.renderEditor.only_changed_about") }, onlyChanged, h("span", {}, tr("ui.renderEditor.only_changed"))),
    h("input", { placeholder: tr("ui.renderEditor.search"), id: "settings-search", value: settingsSearch, oninput: (e: Event) => { settingsSearch = (e.target as HTMLInputElement).value; filter(); } }),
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
    const heading = h("h3", {}, section ? `[${section}]` : tr("ui.renderEditor.top_of_file"));
    headings.push({ el: heading, section });
    el.append(heading);
    for (const k of schema.keys.filter((x) => x.section === section)) {
      const own = values[k.key];
      const fromProfile = profile?.values[k.key];
      // Unset: "default" where the key takes it, else the value in the layer's own file.
      const takesDefault = k.values.includes("default") || k.valuesText.split(",").some((v) => v.trim() === "default");
      const shown = own ?? (target.kind === "player" ? fromProfile : undefined) ?? (takesDefault ? "default" : k.templateValue);
      const source = own !== undefined ? (target.kind === "player" ? "override" : "profile") : target.kind === "player" && fromProfile !== undefined ? "profile" : "default";
      const by = k.env ? setBy.get(k.env.toUpperCase()) : undefined;
      const envWins = !!k.env && envSet.has(k.env);
      const from = own === undefined ? (source === "profile" ? tr("ui.renderEditor.from_profile", { name: profile?.name ?? "" }) : tr("ui.source.default"))
        : [tr(`ui.source.${source}`), presetValues[k.key] === own ? tr("ui.renderEditor.from_preset", { label: appliedTo?.label ?? "" }) : ""].filter(Boolean).join(", ");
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
          h("div", { class: `src ${source === "override" ? "override" : source === "profile" ? "profile" : ""}` }, from),
          by && start ? h("div", { class: "src override", "data-set-by": k.key }, tr("ui.renderEditor.set_by", { from: fromText(start, by.from), line: `${by.name}=${by.value}` }))
            : envWins ? h("div", { class: "src override" }, tr("ui.renderEditor.set_by_the_install_environment_wins")) : null,
          target.kind === "player" && own !== undefined ? btn(tr("ui.renderEditor.clear_override"), () => { delete values[k.key]; return save(); }) : null));
      rows.push({ k, row, changed: own !== undefined || (target.kind === "player" && fromProfile !== undefined) || !!by || envWins });
      el.append(row);
    }
  }
  el.append(nothing);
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
const kindLabel = (k: string) => S.kindDefs?.[k]?.label || k;
const blankInstall = (): Install => ({ id: "", name: "", kind: S.kinds.includes("vodka") ? "vodka" : S.kinds[0] ?? "", exe: "", cacheDir: "", shaderReplace: "", dlssPath: "", streamlineDir: "", sdlPath: "", dlss5Dir: "", console: "", extraEnv: [], options: {} });

function viewInstalls(m: HTMLElement) {
  m.append(h("div", { class: "row" }, h("h2", {}, tr("ui.installs.installs")), h("span", { class: "spacer" }),
    btn(tr("ui.installs.detect_from_a_folder"), async () => {
      const f = await pickFolder();
      if (!f) return;
      showFound((await api.findInstalls(f)).filter((d) => !d.known), tr("ui.installs.nothing_new_found_in_pick_the", { f: f }));
    }, "b primary"),
    btn(tr("ui.layerZip.button"), () => importZip((f) => { showFound(f, ""); }), "b", { id: "import-zip" }),
    btn(tr("ui.installs.find_installs_next_to_the_launcher"), () => findDialog(), "b", { id: "find-installs" }),
    btn(tr("ui.installs.add"), () => { editingInstall = blankInstall(); layerTab = "basics"; layerInfo = null; render(); })));
  for (const f of S.setAside ?? []) m.append(h("div", { class: "warn", "data-set-aside": f }, tr("ui.installs.set_aside", { file: f })));
  const t = h("table", {}, h("tr", {}, ...[tr("ui.installs.name"), tr("ui.installs.kind"), tr("ui.installs.cache"), tr("ui.installs.status"), ""].map((x) => h("th", {}, x))));
  for (const v of S.installs) {
    const i = v.install;
    t.append(h("tr", {}, h("td", {}, i.name, i.id === S.config.defaultInstall ? h("span", { class: "badge" }, tr("ui.badge.default")) : null),
      h("td", { style: "overflow-wrap:normal" }, kindLabel(i.kind)), h("td", { class: "small" }, i.cacheDir, v.sharesCacheWith.length ? h("div", { class: "muted" }, tr("ui.installs.shared_with", { sharesCacheWith: v.sharesCacheWith.join(", ") })) : null),
      h("td", { class: "small" }, v.problems.length ? h("span", { class: "bad" }, v.problems.join(" ")) : h("span", { class: layerStatus(v) === tr("ui.layer.ready") ? "ok" : "warn" }, layerStatus(v)), ...(v.warnings ?? []).map((w) => h("div", { class: "warn" }, `⚠ ${w}`)), v.hasSchema ? (v.reference ? h("div", { class: "muted" }, tr("ui.layer.list_from_own_file")) : null) : h("div", { class: "muted" }, tr("ui.installs.no_settings_schema_yet"))),
      h("td", {}, h("div", { class: "row" },
        btn(tr("ui.installs.edit"), () => { editingInstall = structuredClone(i); layerTab = "basics"; layerInfo = null; render(); setTimeout(() => document.getElementById("layer-page")?.scrollIntoView({ block: "start" })); }),
        btn(tr("ui.installs.duplicate"), () => { editingInstall = { ...structuredClone(i), id: "", name: copyOf(i.name), dataDir: "" }; layerTab = "basics"; layerInfo = null; render(); }),
        btn(tr("ui.installs.check"), () => afterAddInstall(i, false)),
        btn(tr("ui.installs.folder"), () => api.open(i.exe)),
        btn(tr("ui.installs.remove"), async () => { if (await ask(tr("ui.installs.remove_from_the_list_its_files", { name: i.name }))) { await api.removeInstall(i.id); await refresh(); } }, "b danger")))));
  }
  if (!S.installs.length) t.append(h("tr", {}, h("td", { colspan: "5", class: "muted" }, tr("ui.installs.no_installs_yet_use_detect_from"))));
  m.append(t, typeFilesPanel({ h, btn }, S.typeFiles ?? [], {
    reload: async () => { await api.reloadLayerTypes(); await refresh(); return tr("ui.typeFiles.reloaded"); },
    seen: async () => { await api.seenLayerTypes(); await refresh(); },
    openFolder: () => api.open(`${S.root}\\layer-types`),
  }));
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
  list.replaceChildren(...(found.length ? found.map(foundRow)
    : [h("p", { class: "muted" }, wider ? tr("ui.findDialog.no_installs_found") : tr("ui.findDialog.no_installs_found_tick_the_box"))]));
  status.textContent = tr("ui.findDialog.install_found_not_added_yet", { length: found.length, length2: found.filter((f) => !f.known).length });
}
let findProgress: ((done: number, total: number, folder: string) => void) | null = null;
void listen<{ done: number; total: number; folder: string }>("find-progress", (ev) => findProgress?.(ev.payload.done, ev.payload.total, ev.payload.folder));

let detectedNotes: Detected | null = null;
const foundType = (f: Detected) => (f.install.kind ? kindLabel(f.install.kind) : tr("ui.typeFiles.not_recognised"));
/** Fills the new-layer form in from a folder that was found. */
function useFound(f: Detected) {
  editingInstall = f.install;
  detectedNotes = f;
  layerTab = "basics";
  closeModal();
  view = "installs";
  render();
}
const foundRow = (f: Detected) => h("div", { class: "row", "data-found": f.install.name },
  h("span", {}, h("b", {}, f.install.name), ` · ${foundType(f)} · ${f.layout}`, f.known ? h("span", { class: "badge" }, tr("ui.findDialog.already_added")) : null, h("div", { class: "muted small" }, f.install.exe)),
  h("span", { class: "spacer" }), f.known ? null : btn(tr("ui.findDialog.use"), () => useFound(f), "b primary"));
function showFound(found: Detected[], none: string) {
  if (!found.length) return none;
  if (found.length === 1) { useFound(found[0]); return tr("ui.showFound.filled_in_from_the_folder_check"); }
  modal(h("h2", {}, tr("ui.showFound.found")), h("p", { class: "muted" }, tr("ui.showFound.pick_one_to_fill_in_the")),
    ...found.map(foundRow), h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.findDialog.close"), closeModal)));
}

type LayerTab = "basics" | "files" | "launch" | "inis" | "preload";
let layerTab: LayerTab = "basics";
/** What the open layer page loaded for its layer (its data folder, ini files, options found). */
let layerInfo: { id: string; page: LayerPage | null; files: InstallFiles | null; libraries?: libs.LayerLibrary[] } | null = null;
let foundSearch = "";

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
    const kindSel = h("select", { onchange: (e: Event) => { d.kind = (e.target as HTMLSelectElement).value; render(); } }, ...(S.kinds.includes(d.kind) ? [] : [h("option", { value: d.kind, selected: true }, d.kind || tr("ui.typeFiles.choose"))]), ...S.kinds.map((k) => h("option", { value: k, selected: k === d.kind }, kindLabel(k))));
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
          btn(tr("ui.installForm.use_it"), async () => { await api.savePaths({ gameDir: detectedNotes!.gameDir!, gameExeName: S.config.gameExeName, playersRoot: S.config.playersRoot, backupKeep: S.config.backupKeep, saveManagerDir: S.config.saveManagerDir, theme: S.config.theme }); await refresh(); return tr("ui.installForm.game_folder_set"); })) : null,
        cmdVars({ h, btn }, detectedNotes)) : null];
  }
  if (tab === "files") {
    const path = (k: "shaderReplace" | "dlssPath" | "streamlineDir" | "sdlPath" | "dlss5Dir") => pathInput(d[k] ?? "", (v) => (d[k] = v));
    const dlss5Path = path("dlss5Dir");
    (dlss5Path[0] as HTMLInputElement).placeholder = tr("ui.installForm.dlss5_default");
    (dlss5Path[0] as HTMLInputElement).id = "install-dlss5-dir";
    const rows = !d.id ? [h("p", { class: "muted" }, tr("ui.layer.save_first"))] : !info?.files ? [loading()] : info.files.files.map((r) => fileRow(d, r));
    const shared = d.id && info?.files ? info.libraries ?? [] : [];
    return [intro(tr("ui.layer.files_about")), libs.layerBar(d.id, shared), ...(d.id && info?.files ? [filesTable([...rows, ...libs.otherRows(d.id, shared, info.files.files)])] : rows),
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
  // Prepare: for the current player, as on Play, and with every single step at hand.
  const modes = preloadModesOf(d as Install);
  const pg = info?.page;
  const saved = S.config.installs.find((i) => i.id === d.id);
  const p = current()?.player;
  const busy = !!S.running || !!activeJob();
  let last: PrepareStatus | null = null;
  return [intro(tr("ui.layer.preload_about")),
    !saved ? h("p", { class: "muted" }, tr("ui.layer.save_first")) : !p ? h("p", { class: "muted" }, tr("ui.players.pick_a_player")) : h("div", { class: "row", id: "layer-prepare" },
      h("div", { style: "flex:1" }, h("div", { class: "muted small" }, tr("ui.layer.prepare_for", { name: p.name })), prepareStatusLine(p, saved, (s) => { last = s; })),
      btn(tr("ui.prepare.prepare"), () => prepareDialog(p, saved, last), "b primary", { id: "layer-prepare-open", disabled: busy })),
    modes.length ? h("h4", {}, tr("ui.layer.single_steps")) : null,
    modes.length ? h("div", { id: "preload-modes" }, ...modes.map((m) => h("div", { class: "checkline", "data-step-mode": m.id },
      h("div", { class: "row" }, h("b", {}, m.label), h("span", { class: "spacer" }),
        saved && p ? btn(tr("ui.preload.run"), () => startPrepare(p, saved, `mode:${m.id}`), "b small", { disabled: busy }) : null),
      h("div", { class: "muted small" }, m.about)))) : h("p", { class: "muted" }, tr("ui.layer.no_preload_modes")),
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
  return fileLine({
    id: { "data-component": r.component }, cls: CLS[r.status], icon: ICON[r.status], label: r.label, required: r.required, purpose: r.purpose,
    from: [...fromWords(r, exeDir), h("label", {}, tr("ui.files.where"), whereSel), h("label", {}, tr("ui.files.how"), howSel)],
    result: [r.detail,
      r.copyBlocked?.length ? h("div", { class: "warn" }, tr("ui.files.copy_blocked", { files: r.copyBlocked.join(", "), to: r.copyTo ?? "" })) : null,
      r.component === "FrameWarp" ? h("div", { class: "muted" }, tr("ui.files.framewarp_note")) : null],
    buttons: [
      r.status === "ok" ? null : btn(tr("ui.files.get"), () => runScript(r.script, args, () => loadLayerInfo(d.id)), "b small primary", { title: r.script }),
      btn(tr("ui.files.find"), () => findFileDialog(d, r), "b small", { "data-find": r.component }),
      btn(tr("ui.files.import"), async () => {
        const f = await pickFile(undefined, ["dll"]);
        if (!f) return;
        const to = await api.importComponentFile(d.id, r.component, f);
        await loadLayerInfo(d.id);
        return tr("ui.files.imported", { to });
      }, "b small"),
      lib ? libs.shareButton(d.id, lib) : null,
      r.copyBlocked?.length ? btn(tr("ui.files.replace"), async () => { const n = await api.replaceFileCopies(d.id, r.component); await loadLayerInfo(d.id); return tr("ui.files.replaced", { n }); }, "b small danger") : null,
    ],
  });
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
  const opts = optionFields(d, d.options, (o) => unset(o), ver);
  const pg = info?.page;
  const named = new Set(optionsOf(d).map((o) => o.env).filter(Boolean) as string[]);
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
    d.id ? h("div", { class: "row" }, btn(tr("ui.command.show_saved"), () => commandDialog(undefined, d.id), "b small", { id: "layer-show-command" }), h("span", { class: "muted small" }, tr("ui.command.saved_only"))) : null,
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
  if (inst && S.installs.find((x) => x.install.id === inst.id)?.caps?.preload === false) return [];
  return (inst && S.kindDefs?.[inst.kind]?.preloadModes) || [];
}

/** The preparation running now, if one is. */
export const activeJob = () => (S?.job && S.job.ok === null ? S.job : null);

/** Starts a preparation; the back end runs its steps, this only shows them. */
async function startPrepare(p: Player, inst: Install, choice: string) {
  closeModal();
  await startRun(async () => { S.job = await api.prepareStart(p.id, inst.id, choice); return S.job; });
}

/** The choices: Quick and Full, what is still to fix on this PC, and the single steps folded shut. */
export function prepareDialog(p: Player, inst: Install, st: PrepareStatus | null) {
  const go = (choice: string, label: string, cls: string) => btn(label, () => startPrepare(p, inst, choice), cls, { disabled: !!S.running || !!activeJob(), "data-prepare": choice });
  const row = (choice: string, title: string, about: string, best: boolean) => h("div", { class: "checkline" },
    h("div", { class: "row" }, h("b", {}, title), best ? h("span", { class: "badge" }, tr("ui.preload.recommended")) : null, h("span", { class: "spacer" }),
      go(choice, st?.state === "partly" && st.choice === choice ? tr("ui.prepare.continue") : tr("ui.preload.run"), best ? "b primary" : "b")),
    h("div", { class: "muted small" }, about));
  const modes = preloadModesOf(inst);
  const fixes = h("div", { id: "prepare-fixes" });
  // Some builds have no preparation of their own.
  if (st?.nothing) {
    modal(h("h2", {}, tr("ui.prepare.title", { name: inst.name })), h("p", { id: "prepare-nothing" }, tr("ui.prepare.nothing_about")),
      h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.findDialog.close"), closeModal)));
    return;
  }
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
      : s.state === "ready" ? tr("ui.prepare.ready", { when: when(s.date) }) : s.nothing ? tr("ui.prepare.nothing") : s.filled ? tr("ui.prepare.filled") : tr(`ui.prepare.${s.state}`)));
    if (s.state !== "none" && s.notes.length) el.append(h("div", { class: "muted small" }, ...s.notes.map((n) => h("div", {}, n))));
  }).catch(() => undefined);
  return el;
}

const STEP_MARK: Record<string, string> = { waiting: "○", running: "▶", done: "✓", warned: "⚠", nothing: "⚠", failed: "✗", stopped: "■" };
/** The steps of the running preparation, or of the last one. */
function jobPanel(j: PrepareJob) {
  const name = (id: string) => {
    const known = ["check", "reference", "seed", "translate", "preload", "run"].find((k) => id === k || id.startsWith(`${k}:`));
    return known ? tr(`ui.prepare.step.${known}`) : id;
  };
  return h("div", { class: "panel", id: "job" },
    h("h3", { style: "margin-top:0" }, j.ok === null ? tr("ui.prepare.running", { name: j.installName }) : j.ok ? tr("ui.prepare.finished", { name: j.installName }) : tr("ui.prepare.not_finished", { name: j.installName })),
    ...j.steps.map((s) => h("div", { "data-step": s.id, "data-state": s.state, class: s.state === "failed" || s.state === "nothing" ? "bad" : s.state === "waiting" ? "muted" : "" },
      `${STEP_MARK[s.state]} ${name(s.id)}`, s.note ? h("div", { class: "muted small", style: "white-space:pre-line;margin-left:18px" }, s.note) : null,
      s.state === "running" && s.id === "preload" ? h("div", { class: "warn small", style: "margin-left:18px" }, tr("ui.prepare.leave_window")) : null)),
    j.ok === null && !S.running ? h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.runPanel.stop"), () => stopRun(false), "b", { disabled: j.stopping, id: "job-stop" })) : null);
}

/** Stop: the layer closes, and the back end starts no later step. */
const stopRun = (force: boolean) => api.stop(force);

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
        : left !== null ? h("span", {}, p?.unit === "shaders" ? tr("ui.runPanel.shaders_left", { left }) : p?.unit === "files" ? tr("ui.runPanel.files_left", { left }) : tr("ui.runPanel.pipelines_left", { left })) : null,
      !p?.complete && p?.rate ? h("span", { class: "muted" }, tr("ui.runPanel.rate", { rate: p.rate.toFixed(0) })) : null,
      !p?.complete && p?.etaSecs ? h("span", {}, tr("ui.runPanel.eta", { v0: mins(p.etaSecs) })) : null,
      h("span", { class: "spacer" }), liveSwitch,
      btn(tr("ui.runPanel.stop"), async () => { await stopRun(false); return tr("ui.runPanel.asked_the_game_to_close_if"); }),
      btn(tr("ui.runPanel.force_stop"), async () => { if (await ask(tr("ui.runPanel.terminate_the_layer_now_work_already"))) await stopRun(true); }, "b danger")),
    frac !== null ? h("div", { class: "bar", style: "margin-top:8px" }, h("div", { style: `width:${(frac * 100).toFixed(1)}%` })) : null,
    r.mode === "play" && !liveOn ? h("p", { class: "muted small", id: "live-off" }, tr("ui.runPanel.live_log_off_the_game_s")) : null,
    r.mode !== "play" ? h("p", { class: "muted small", id: "run-hint" }, r.mode === "translate" || p?.unit ? tr("ui.runPanel.keep_off_the_window") : tr("ui.runPanel.the_first_minutes_are_slow_the")) : null);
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
export function perfPanel(p: Perf) {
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
