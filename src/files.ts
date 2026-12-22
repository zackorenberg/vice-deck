// The one table of a layer's files: on its Files tab (with where each comes from to choose),
// after Check, and on Tools.
import type { FileResult } from "./api";
import { t as tr } from "./i18n";
import { h, type Kid } from "./ui";

export type Line = {
  /** data-… attributes that name the row. */
  id: Record<string, string>;
  cls: string; icon: string; label: string; required?: boolean; purpose: string;
  /** Where it comes from: words, or the controls that choose it. */
  from: Kid[];
  result: Kid[];
  buttons: Kid[];
};

export const filesTable = (rows: Kid[]) => h("table", { class: "files" },
  h("thead", {}, h("tr", {}, ...["", tr("ui.fileRows.component"), tr("ui.fileRows.from"), tr("ui.fileRows.result"), ""].map((x) => h("th", {}, x)))),
  h("tbody", {}, ...rows));

export const fileLine = (l: Line) => h("tr", l.id,
  h("td", { class: l.cls }, l.icon),
  h("td", {}, h("b", {}, l.label), l.required ? h("span", { class: "badge" }, tr("ui.badge.required")) : null, h("div", { class: "muted small" }, l.purpose)),
  h("td", { class: "small from" }, ...l.from), h("td", { class: "small" }, ...l.result),
  h("td", {}, l.buttons.some(Boolean) ? h("div", { class: "stack" }, ...l.buttons) : null));

const norm = (p: string) => p.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase();
/** In words, with the folder under it. */
export function fromWords(r: FileResult, exeDir: string): Kid[] {
  const f = norm(r.folder), exe = norm(exeDir);
  const word = r.sharedFrom ? tr("ui.files.from_shared") : r.chosen || !(f === exe || f.startsWith(`${exe}\\`)) ? tr("ui.files.from_own") : tr("ui.files.from_beside");
  return [word, h("div", { class: "muted" }, r.sharedFrom || r.folder)];
}
