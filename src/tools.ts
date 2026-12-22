// The Tools and Troubleshooting pages.
import { listen } from "@tauri-apps/api/event";
import { api, type PortableRequest } from "./api";
import { checkRow, exeFolder, fileRows } from "./details";
import { t as tr } from "./i18n";
import * as libs from "./libraries";
import { activeJob, checkInfos, checkResults, current, filesResult, installOf, prepareDialog, S, setCheckInfos, setFilesResult, startRun } from "./main";
import { dlss5Dialog, modsDialog } from "./mods";
import { when } from "./saves";
import { trashPanel } from "./trash";
import { ask, btn, closeModal, h, kb, modal, pickFile, pickFolder, runScript, toast } from "./ui";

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
  // The shared libraries of the layers that are ticked go along with them.
  const shared = h("div", { id: "portable-shared" });
  const drawShared = () => {
    const used = (plan.shared ?? []).filter((s) => s.layers.some((id) => req.layers.some((l) => l.id === id)));
    const ready = used.filter((s) => s.bytes), not = used.filter((s) => !s.ready);
    const bytes = used.reduce((a, s) => a + s.bytes, 0);
    shared.replaceChildren(...[
      ready.length ? h("p", { class: "muted small" }, tr("ui.portable.shared", { size: kb(bytes), names: ready.map((s) => s.label).join(", ") })) : null,
      not.length ? h("p", { class: "warn small" }, tr("ui.portable.shared_not_ready", { names: not.map((s) => s.label).join(", ") })) : null,
    ].filter(Boolean) as Node[]);
    return bytes;
  };
  const total = () => {
    let b = drawShared();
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
    shared,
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

// ---------- tools ----------
export function viewTools(m: HTMLElement) {
  const cur = current();
  const inst = installOf(cur?.player);
  const kind = inst ? S.kindDefs?.[inst.kind] : undefined;
  m.append(h("h2", {}, tr("ui.tools.tools")), h("p", { class: "muted" }, tr("ui.tools.layer_and_player", { layer: inst?.name ?? tr("ui.common.none"), player: cur?.player.name ?? tr("ui.common.none") })));
  const dis = !!S.running || !!activeJob() || !inst || !cur;
  m.append(h("div", { class: "panel" },
    h("div", { class: "row" }, btn(tr("ui.prepare.prepare"), async () => { if (cur && inst) prepareDialog(cur.player, inst, await api.prepareStatus(cur.player.id, inst.id).catch(() => null)); }, "b", { disabled: dis, id: "tools-prepare" }), h("span", { class: "muted small" }, tr("ui.tools.prepare_about"))),
    h("div", { class: "row", style: "margin-top:8px" }, btn(tr("ui.tools.show_active_paths"), () => startRun(() => api.tool("config", cur?.player.id)), "b", { disabled: dis }),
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
  else void api.checkList().then((l) => { setCheckInfos(l); drawChecks(); });

  // Install files.
  m.append(h("h3", {}, tr("ui.libs.title")), libs.toolsPanel());
  const files = h("div", { id: "files" }, filesResult && inst && filesResult.installName === inst.name ? fileRows(filesResult, exeFolder(inst)) : null);
  m.append(h("h3", {}, tr("ui.tools.install_files")), h("div", { class: "panel" },
    h("div", { class: "row" }, h("span", { class: "muted small", style: "flex:1" }, tr("ui.tools.the_game_files_the_shader_replace")),
      btn(tr("ui.tools.check_install_files"), async () => {
        files.replaceChildren(h("div", { class: "spinner" }));
        const found = await api.installFiles(inst?.id);
        setFilesResult(found);
        files.replaceChildren(fileRows(found, exeFolder(inst!), recheck));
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

  m.append(h("h3", {}, tr("ui.trash.title")), trashPanel());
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
export function viewTrouble(m: HTMLElement) {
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
export function errorPanel(e: { title: string; codes: (number | string)[]; causes: string[]; steps: string[]; source: string }) {
  return h("div", { class: "panel" }, h("h3", { style: "margin-top:0" }, e.title), h("div", { class: "muted small" }, e.codes.join(" / ")),
    ...e.causes.map((c) => h("p", {}, c)), h("ol", {}, ...e.steps.map((s) => h("li", {}, s))),
    h("div", { class: "muted small" }, tr("ui.errorPanel.source_bundle_logs_and_run_them", { source: e.source })));
}
