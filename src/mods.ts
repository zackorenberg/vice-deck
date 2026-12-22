// The mods dialog and the DLSS 5 dialog.
import { api, type ModFile, type PlayerCard, type Schema } from "./api";
import { scriptArgs } from "./details";
import { t as tr } from "./i18n";
import { gpu, refresh, S, setSettingsTarget, setView } from "./main";
import { pickChoices, pickLabel, pickOf, profilePick } from "./profiles";
import { ask, askText, btn, closeModal, field, h, modal, pickFile, pickFiles, run, runScript } from "./ui";

// ---------- mods ----------
export async function modsDialog(playerId: string) {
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
/** What VODKA's launcher reckons its DLSS 5 takes, in GB (`neural_rendering` in its budget.ts). */
export function neuralGb(width: number, height: number, scale: string, passes: string, vramGib: number): number {
  const s = parseInt(scale) / 100 || 1, work = width * height * s * s;
  const n = vramGib > 8.01 ? parseInt(passes) || 1 : 1;
  return (n * (260 + Math.round(160 * work / 2073600)) + (n > 1 ? Math.ceil(work * 4 / 2 ** 20) : 0)) / 1024;
}

/** The layer's own DLSS 5 settings (VODKA's `neural_rendering…`), as its settings list has them. */
function ownDlss5(cur: PlayerCard, installId: string, name: string, schema: Schema | null, again: () => Promise<void>): HTMLElement | null {
  const keys = (schema?.keys ?? []).filter((k) => k.key.startsWith("neural_rendering"));
  const title = h("h3", {}, tr("ui.dlss5Dialog.own_title"));
  const inst = S.config.installs.find((i) => i.id === installId);
  if (!schema) return inst?.kind === "vodka" ? h("div", { id: "dlss5-own" }, title, h("p", { class: "muted small" }, tr("ui.dlss5Dialog.own_no_list"))) : null;
  if (!keys.length) return null;
  const p = cur.player, prof = S.profiles.find((x) => x.id === (p.profile || S.config.defaultProfile));
  const below = prof?.values ?? {}, now = { ...below, ...p.overrides };
  const set = (key: string, v: string) => run(async () => {
    const overrides = { ...p.overrides };
    if (v) overrides[key] = v; else delete overrides[key];
    await api.updatePlayer({ ...p, overrides });
    await refresh();
    await again();
  });
  const res = { ...inst?.options, ...prof?.options, ...p.options }.resolution || now.resolution || "";
  const [w, ht] = /^\d+x\d+$/.test(res) ? res.split("x").map(Number) : [1920, 1080];
  const vram = gpu?.vramGib ?? 0;
  const size = { gb: neuralGb(w, ht, now.neural_rendering_scale ?? "", now.neural_rendering_passes ?? "", vram).toFixed(1), size: `${w} × ${ht}` };
  return h("div", { id: "dlss5-own" }, title,
    h("p", { class: "small" }, tr("ui.dlss5Dialog.own_about", { name, player: p.name })),
    ...keys.map((k) => {
      const mine = p.overrides[k.key] ?? "";
      const sel = h("select", { "data-neural": k.key, onchange: () => set(k.key, sel.value) },
        h("option", { value: "" }, tr("ui.dlss5Dialog.own_not_set", { value: below[k.key] ?? "default" })),
        ...k.values.map((v) => h("option", { value: v, selected: v === mine }, v))) as HTMLSelectElement;
      return field(k.label, sel, h("span", { class: "muted small" }, k.description));
    }),
    h("p", { class: "small", id: "dlss5-own-vram" }, now.neural_rendering === "on" ? tr("ui.dlss5Dialog.own_vram", size) : tr("ui.dlss5Dialog.own_vram_off", size),
      parseInt(now.neural_rendering_passes ?? "") > 1 && vram > 0 && vram <= 8.01 ? ` ${tr("ui.dlss5Dialog.own_one_pass")}` : ""));
}

/** DLSS 5 (experimental): its own folder beside the layer, filled by Get-DLSS5.cmd or from files
 *  picked here; turned on per install or per player as the "dlss5" launch option. */
export async function dlss5Dialog(playerId: string) {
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
  const installId = cur?.player.install || S.config.defaultInstall;
  const own = cur ? ownDlss5(cur, installId, v.installName, await api.schema(installId).catch(() => null), again) : null;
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
      btn(tr("ui.dlss5Dialog.save_this_reshade_setup_as_a"), async () => { const n = await askText(tr("ui.dlss5Dialog.reshade_profile_name"), tr("ui.dlss5Dialog.dlss_5")); if (!n) return; const v2 = await api.reshadeFromDlss5(playerId, n); closeModal(); setSettingsTarget({ kind: "reshade", id: v2.id }); setView("settings"); await refresh(); return tr("ui.dlss5Dialog.reshade_profile_made", { name: v2.name }); }, "b", { id: "dlss5-save-reshade" })),
    h("p", { class: "muted small" }, tr("ui.dlss5Dialog.off_unless_a_settings_profile_or", { v0: v.onForPlayer === "on" ? tr("ui.dlss5Dialog.now_on") : tr("ui.dlss5Dialog.now_off"), v1: cur?.player.name ?? tr("ui.dlss5Dialog.this_player") })),
    h("ul", { class: "small" },
      h("li", {}, tr("ui.dlss5Dialog.in_the_game_choose_dlss_as")),
      h("li", {}, tr("ui.dlss5Dialog.with_the_player_s_mods_set")),
      h("li", {}, tr("ui.dlss5Dialog.nr_needs_streamline_note")),
      h("li", {}, tr("ui.dlss5Dialog.untested_with_this_layer_if_the"))),
    own,
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.dlss5Dialog.close"), closeModal, "b primary")));
}
