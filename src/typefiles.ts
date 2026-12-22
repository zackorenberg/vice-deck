// The Layers page's part about layer types: the files in layer-types\, what is new, changed or
// wrong with them, and Reload. The page's own helpers are passed in, so this file has no state.
import type { TypeFile } from "./api";
import { t as tr } from "./i18n";

type Kid = Node | string | null | undefined | false;
export type Helpers = {
  h: (tag: string, attrs?: Record<string, unknown>, ...kids: Kid[]) => HTMLElement;
  btn: (label: string, onclick: () => unknown, cls?: string, attrs?: Record<string, unknown>) => HTMLElement;
};
export type Actions = { reload: () => Promise<unknown>; seen: () => Promise<unknown>; openFolder: () => unknown };

const title = (f: TypeFile) =>
  f.state === "broken" ? tr("ui.typeFiles.broken", { file: f.file })
    : f.changesBuiltIn ? tr("ui.typeFiles.changes", { file: f.file, label: f.label })
      : tr("ui.typeFiles.adds", { file: f.file, label: f.label });

const badge = (f: TypeFile) =>
  f.state === "new" ? tr("ui.typeFiles.new") : f.state === "changed" ? tr("ui.typeFiles.changed") : "";

/** One file: what it is about, what is wrong with it, and what it can run while it is new. */
function row({ h }: Helpers, f: TypeFile): HTMLElement {
  const b = badge(f);
  return h("div", { class: "panel inner", "data-type-file": f.file },
    h("div", {}, h("b", { class: f.state === "broken" ? "bad" : "" }, title(f)), b ? h("span", { class: "badge" }, b) : null),
    ...f.notes.map((n) => h("div", { class: f.state === "broken" ? "bad small" : "warn small" }, n)),
    b && f.commands.length ? h("div", { class: "small" }, h("div", { class: "muted" }, tr("ui.typeFiles.can_run")),
      ...f.commands.map((c) => h("div", { "data-command": c.what }, `${c.what}: `, h("code", {}, c.line), c.admin ? h("span", { class: "badge" }, tr("ui.typeFiles.as_admin")) : null))) : null);
}

/** The panel under the layers table: open while a file needs a look, one line otherwise. */
export function typeFilesPanel(ui: Helpers, files: TypeFile[], on: Actions): HTMLElement {
  const { h, btn } = ui;
  const fresh = files.some((f) => badge(f));
  return h("div", { class: "panel", id: "type-files" },
    h("div", { class: "row" }, h("h3", { style: "margin:0" }, tr("ui.typeFiles.title")), h("span", { class: "spacer" }),
      fresh ? btn(tr("ui.typeFiles.seen"), on.seen, "b primary", { id: "type-files-seen" }) : null,
      btn(tr("ui.typeFiles.open_folder"), on.openFolder),
      btn(tr("ui.typeFiles.reload"), on.reload, "b", { id: "type-files-reload" })),
    h("p", { class: "muted small" }, tr("ui.typeFiles.about")),
    ...files.map((f) => row(ui, f)));
}
