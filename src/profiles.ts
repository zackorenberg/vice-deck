// Settings profiles: from presets and other layers' settings files, their DLSS 5 and ReShade links, and ReShade profiles.
import { save as pickSave } from "@tauri-apps/plugin-dialog";
import { api, type Install, type Preset, type Profile, type ReshadeProfile } from "./api";
import { t as tr } from "./i18n";
import { joined, parts, presetValues } from "./presets";
import { consoleNote, consoleProfileNames, current, gpu, groupedOptions, layerVersion, optControl, optionsOf, presetsFor, changesFold, qualityRow, refresh, S, setSettingsTarget, settingsInstall, setView } from "./main";
import { ask, askText, btn, closeModal, copyOf, field, fold, h, modal, pickFile, pickFiles, pickFolder, run } from "./ui";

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
export function pickOf(reshade: string | undefined, dlss5: string | undefined): string {
  if (reshade === "none") return "install";
  if (reshade) return reshade;
  return dlss5 === "on" ? "install" : dlss5 === "off" ? "off" : "";
}
export function pickLabel(v: string): string {
  if (!v || v === "off") return tr("ui.pickLabel.off");
  if (v === "install") return tr("ui.pickLabel.on_the_install_s_reshade_setup");
  return tr("ui.pickLabel.on", { v0: S.reshadeProfiles?.find((r) => r.id === v)?.name ?? tr("ui.pickLabel.missing", { id: v }) });
}
/** The choices of a DLSS 5 / ReShade select, after its first ("not chosen here") entry. */
export const pickChoices = (): [string, string][] => [["off", tr("ui.pickChoices.off")], ["install", pickLabel("install")], ...(S.reshadeProfiles ?? []).map((r) => [r.id, pickLabel(r.id)] as [string, string])];
export const profilePick = (p: Profile | undefined) => pickOf(p?.reshade, p?.options?.dlss5);

/** What a settings profile brings besides its settings.ini values. */
export function profileBrings(p: Profile | undefined): string {
  if (!p) return "";
  const pick = profilePick(p);
  return pick && pick !== "off" ? tr("ui.profileBrings.dlss_5", { v0: pickLabel(pick) }) : "";
}

/** DLSS 5, ReShade profile and the other launch options a settings profile sets. */
export function profileLinks(profile: Profile, inst: Install | undefined): HTMLElement {
  const kind = inst ? S.kindDefs?.[inst.kind] : undefined;
  const save = async (change: Partial<Profile>) => { await api.saveProfile({ ...profile, ...change }, false); await refresh(); };
  const setOpt = (key: string, v: string) => {
    const o = { ...(profile.options ?? {}) };
    if (v) o[key] = v; else delete o[key];
    return run(() => save({ options: o }));
  };
  const opts = optionsOf(inst);
  const sel = (id: string, value: string, choices: [string, string][], onchange: (v: string) => unknown, title = "") =>
    h("select", { id, title, onchange: (e: Event) => onchange((e.target as HTMLSelectElement).value) }, ...choices.map(([v, l]) => h("option", { value: v, selected: v === value }, l)));
  const others = opts.filter((o) => o.key !== "dlss5");
  const consoleName: Record<string, string> = { ...consoleProfileNames(), "series-x": tr("ui.profileLinks.series_x"), "series-s": tr("ui.profileLinks.series_s") };
  const setCount = others.filter((o) => profile.options?.[o.key]).length;
  const ver = layerVersion(inst?.id);
  const cNote = consoleNote(profile.options?.console || inst?.console || "");
  const saveValues = (next: Record<string, string>) => {
    const n = parts(next);
    return save({ values: n.settings, options: { ...n.options, ...(n.console ? { console: n.console } : {}) } });
  };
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
        qualityRow(presetsFor(inst?.id), joined(profile.values, profile.options ?? {}), joined(profile.values, profile.options ?? {}), `profile.${profile.id}`, inst?.id, saveValues),
        h("span", { class: "muted small" }, tr("ui.quality.for_profile"))) : null),
    changesFold(`profile.${profile.id}`, profile.name, joined(profile.values, profile.options ?? {}), joined({}, inst?.options ?? {}, inst?.console), inst?.id, saveValues),
    others.length ? fold("profile-launch-options", { class: "more-opts", id: "pl-more" },
      tr("ui.profileLinks.launch_options", { v0: setCount ? tr("ui.profileLinks.set", { setCount: setCount }) : "" }),
      h("div", { class: "quick" }, ...groupedOptions(others, (o) => h("label", { class: "q" }, h("span", { class: "ql" }, o.label),
        optControl(o, profile.options?.[o.key] ?? "", tr("ui.profileLinks.not_set_the_install_s_2"), kind?.label ?? "", ver, (v) => setOpt(o.key, v), `pl-opt-${o.key}`)), "profile", (kids) => h("div", { class: "quick" }, ...kids)))) : null,
    h("p", { class: "muted small", style: "margin-bottom:0" }, tr("ui.profileLinks.order_at_play_the_layer_s")));
}

export async function presetDialog() {
  const presets: Preset[] = await api.profilePresets();
  modal(h("h2", {}, tr("ui.presetDialog.new_profile_from_a_preset")),
    h("p", { class: "small" }, tr("ui.presetDialog.starting_points_each_makes_a_new")),
    ...presets.map((pr) => h("div", { class: "panel", "data-preset": pr.id },
      h("div", { class: "row" }, h("b", {}, pr.name), h("span", { class: "spacer" }),
        btn(tr("ui.presetDialog.make_this_profile"), async () => {
          const n = await askText(tr("ui.presetDialog.profile_name"), pr.name);
          if (!n) return;
          const p = await api.profileFromPreset(pr.id, n);
          setSettingsTarget({ kind: "profile", id: p.id });
          closeModal();
          await refresh();
          return tr("ui.presetDialog.profile_made", { name: p.name });
        }, "b small")),
      h("div", { class: "small" }, pr.about),
      h("div", { class: "muted small" }, [keyValues(pr.values), pr.options.dlss5 ? tr("ui.presetDialog.dlss_5", { dlss5: pr.options.dlss5 }) : ""].filter(Boolean).join(" · ")))),
    // The quality presets (Max FPS … Quality, PS5 Pro), for the layer the editor shows.
    ...presetsFor(settingsInstall || S.config.defaultInstall).map((q) => {
      const values = { ...q.settings, ...(gpu?.vendor === "nvidia" ? q.settingsNvidia : q.settingsOther) };
      const picked = parts(presetValues(q, gpu?.vendor === "nvidia"));
      const options = { ...picked.options, ...(picked.console ? { console: picked.console } : {}) };
      return h("div", { class: "panel", "data-preset": `quality-${q.id}` },
        h("div", { class: "row" }, h("b", {}, q.label), h("span", { class: "spacer" }),
          btn(tr("ui.presetDialog.make_this_profile"), async () => {
            const n = await askText(tr("ui.presetDialog.profile_name"), q.label);
            if (!n) return;
            const p = await api.saveProfile({ version: 1, id: "", name: n, values, about: q.about, ...(Object.keys(options).length ? { options } : {}) }, false);
            setSettingsTarget({ kind: "profile", id: p.id });
            closeModal();
            await refresh();
            return tr("ui.presetDialog.profile_made", { name: p.name });
          }, "b small")),
        h("div", { class: "small" }, q.about),
        h("div", { class: "muted small" }, tr("ui.presetDialog.quality_values", { n: Object.keys(values).length })));
    }),
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.presetDialog.close"), closeModal)));
}

export async function importIniDialog(extra?: string) {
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

export function newReshadeDialog() {
  const cur = current();
  const name = h("input", { placeholder: tr("ui.newReshadeDialog.name"), value: tr("ui.newReshadeDialog.default_name") }) as HTMLInputElement;
  const done = async (v: ReshadeProfile) => { setSettingsTarget({ kind: "reshade", id: v.id }); setView("settings"); closeModal(); await refresh(); return tr("ui.newReshadeDialog.reshade_profile_made", { name: v.name }); };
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

export function reshadeEditor(el: HTMLElement, id: string) {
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
    btn(tr("ui.reshadeEditor.duplicate"), async () => { const n = await askText(tr("ui.reshadeEditor.name_of_the_copy"), copyOf(r.name), tr("ui.reshadeEditor.duplicate")); if (n) { const c = await api.reshadeDuplicate(id, n); setSettingsTarget({ kind: "reshade", id: c.id }); await refresh(); } }, "b", { id: "rs-duplicate" }),
    btn(tr("ui.reshadeEditor.export"), async () => { const to = await pickSave({ defaultPath: `${r.id}.zip`, filters: [{ name: "zip", extensions: ["zip"] }] }); if (to) { await api.reshadeExport(id, to); return tr("ui.reshadeEditor.saved", { to: to }); } }),
    btn(tr("ui.reshadeEditor.remove"), async () => { if (await ask(tr("ui.reshadeEditor.move_the_reshade_profile_to_to", { name: r.name, v1: usedBy.length ? tr("ui.reshadeEditor.use_it", { v0: usedBy.join(", ") }) : "" }))) { await api.reshadeRemove(id); setSettingsTarget(null); await refresh(); } }, "b danger")),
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
