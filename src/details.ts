// Frame-rate details of a session: the draws reading and the charts.
import { api, type Check, type Install, type InstallFiles } from "./api";
import { fileLine, filesTable, fromWords } from "./files";
import { t as tr } from "./i18n";
import * as libs from "./libraries";
import { checkInfos, checkResults, perfPanel, S, setCheckInfos, setFilesResult } from "./main";
import { ask, btn, closeModal, h, modal, runScript } from "./ui";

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

export async function detailsDialog(log: string, title?: string) {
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

export const ICON: Record<string, string> = { ok: "✓", warn: "⚠", bad: "✗", info: "ℹ" };
export const CLS: Record<string, string> = { ok: "ok", warn: "warn", bad: "bad", info: "muted" };

/** A check's result, with its fix button. */
export function checkRow(c: Check, installId?: string, after?: () => void): HTMLElement {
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
export function scriptArgs(script: string, exeDir: string, dlss5Dir?: string | null, gpu = "Auto") {
  return script.toLowerCase() === "get-dlss5.cmd" && dlss5Dir ? [exeDir, gpu || "Auto", dlss5Dir] : script.toLowerCase() === "get-dlss5.cmd" && gpu !== "Auto" ? [exeDir, gpu] : [exeDir];
}

export function fileRows(f: InstallFiles, exeDir: string, again?: () => unknown): HTMLElement {
  const t = filesTable(f.files.map((r) => {
    const [script, args] = r.sharedFrom ? libs.getArgs([r.component], r.sharedFrom) : [r.script, scriptArgs(r.script, exeDir, f.dlss5Dir)];
    const cmd = [`"${f.scriptsDir}\\${script}"`, ...args.map((a) => `"${a}"`)].join(" ");
    return fileLine({
      id: { "data-component": r.component }, cls: CLS[r.status], icon: ICON[r.status], label: r.label, required: r.required, purpose: r.purpose, from: fromWords(r, exeDir), result: [r.detail],
      buttons: r.status === "ok" ? [] : [
        btn(tr("ui.fileRows.run"), () => runScript(script, args, again), "b primary", { "data-run-script": script, title: script }),
        btn(tr("ui.fileRows.copy_command"), async () => { await navigator.clipboard.writeText(cmd); return tr("ui.fileRows.copied", { cmd: cmd }); }, "b", { title: cmd })],
    });
  }));
  return h("div", {}, checkRow(f.game), f.shaders ? checkRow(f.shaders) : null, t,
    h("p", { class: "muted small" }, tr("ui.fileRows.the_launcher_downloads_nothing_the_scripts")),
    h("div", { class: "row" }, btn(tr("ui.fileRows.open_scripts_folder"), () => api.open(f.scriptsDir)), btn(tr("ui.fileRows.open_install_folder"), () => api.open(exeDir))));
}

export const exeFolder = (i: Install) => i.exe.replace(/[\\/][^\\/]*$/, "");

/** After an install is added (or Check is pressed): its files, then the PC checks that need administrator rights. */
export async function afterAddInstall(inst: Install, added: boolean) {
  modal(h("h2", {}, tr("ui.afterAddInstall.checking", { name: inst.name })), h("div", { class: "spinner" }));
  const f = await api.installFiles(inst.id).catch((e) => { closeModal(); throw e; });
  setFilesResult(f);
  if (!checkInfos.length) setCheckInfos(await api.checkList());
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
  const files = h("div", {});
  const showFiles = (x: InstallFiles): void => files.replaceChildren(fileRows(x, exeFolder(inst), async () => showFiles(await api.installFiles(inst.id))));
  showFiles(f);
  modal(h("h2", {}, added ? tr("ui.afterAddInstall.added", { name: inst.name }) : `${inst.name}`), libBox, h("h3", {}, tr("ui.afterAddInstall.install_files")), files,
    h("h3", {}, tr("ui.afterAddInstall.pc_checks_that_need_administrator_rights")), adminBox,
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.afterAddInstall.close"), closeModal, "b primary")));
}
