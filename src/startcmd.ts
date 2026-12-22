// "Show command": what Play would start as things are saved, with where each variable comes from.
// The back end is src-tauri/src/preview.rs; nothing is started or written.
import { invoke } from "@tauri-apps/api/core";
import { t as tr } from "./i18n";
import { btn, closeModal, h, modal } from "./ui";

type From = "type" | "libraries" | "everyLayer" | "layer" | "layerOptions" | "profile" | "player" | "dlss5";
export type StartVar = { name: string; value: string; from: From };
export type StartPreview = { layer: string; player: string; profile: string; dir: string; command: string; vars: StartVar[]; without: string[]; problems: string[] };

/** For a player (the current one when none is named), or for a settings profile on its own. */
export const startPreview = (of: { playerId?: string; installId?: string; profileId?: string }) => invoke<StartPreview>("start_preview", of);

export function fromText(p: StartPreview, from: From): string {
  switch (from) {
    case "type": return tr("ui.command.from_type");
    case "libraries": return tr("ui.command.from_libraries");
    case "everyLayer": return tr("ui.command.from_every_layer");
    case "layer": return tr("ui.command.from_layer", { name: p.layer });
    case "layerOptions": return tr("ui.command.from_layer_options", { name: p.layer });
    case "profile": return tr("ui.command.from_profile", { name: p.profile });
    case "player": return tr("ui.command.from_player", { name: p.player });
    case "dlss5": return tr("ui.command.from_dlss5");
  }
}

/** The same start as lines for a .cmd file. */
const asCmd = (p: StartPreview) => [
  "@echo off", "setlocal",
  ...p.vars.map((v) => `set "${v.name}=${v.value.replace(/%/g, "%%")}"`),
  `cd /d "${p.dir}"`, p.command.replace(/%/g, "%%"),
].join("\r\n");

export async function commandDialog(playerId?: string, installId?: string) {
  const p = await startPreview({ playerId, installId });
  const copy = (label: string, text: string, id: string) => btn(label, async () => { await navigator.clipboard.writeText(text); return tr("ui.command.copied"); }, "b", { id });
  modal(h("h2", {}, tr("ui.command.title", { layer: p.layer })),
    h("p", { class: "muted small" }, tr("ui.command.about")),
    ...p.problems.map((x) => h("p", { class: "bad" }, `✗ ${x}`)),
    h("pre", { class: "small", id: "start-command" }, p.command),
    h("p", { class: "muted small" }, tr("ui.command.starts_in", { dir: p.dir })),
    h("h3", {}, tr("ui.command.variables", { n: p.vars.length })),
    h("table", { class: "vars", id: "start-vars" }, h("tbody", {}, ...p.vars.map((v) => h("tr", { "data-var": v.name },
      h("td", { class: "mono small" }, v.name), h("td", { class: "mono small" }, v.value), h("td", { class: "muted small" }, fromText(p, v.from)))))),
    h("p", { class: "muted small" }, tr("ui.command.windows_too", { names: p.without.map((x) => `${x}*`).join(", ") })),
    h("div", { class: "row" }, copy(tr("ui.command.copy"), p.command, "copy-command"), copy(tr("ui.command.copy_cmd"), asCmd(p), "copy-cmd"),
      h("span", { class: "spacer" }), btn(tr("ui.findDialog.close"), closeModal, "b primary")));
}
