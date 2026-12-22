// Tools → Moved, not deleted: the _to_delete folders, their size, and emptying them for good.
// The back end is src-tauri/src/trash.rs.
import { invoke } from "@tauri-apps/api/core";
import { api } from "./api";
import { t as tr } from "./i18n";
import { ask, btn, fold, h, kb } from "./ui";

type Item = { name: string; bytes: number; folder: boolean; saves: boolean };
type Bin = { id: string; path: string; canEmpty: boolean; bytes: number; items: Item[] };

const about = (id: string): string => ({
  launcher: tr("ui.trash.launcher"), program: tr("ui.trash.program"), nvidia: tr("ui.trash.nvidia"), larp: tr("ui.trash.larp"), sync: tr("ui.trash.sync"),
} as Record<string, string>)[id] ?? id;

const line = (i: Item) => h("li", {}, h("span", { class: "mono" }, i.name), ` · ${kb(i.bytes)}`, i.saves ? h("span", { class: "badge" }, tr("ui.trash.saves")) : null);

/** Lists what will be erased, saves first, and asks. */
function confirmEmpty(b: Bin): Promise<boolean> {
  const saves = b.items.filter((i) => i.saves);
  const rest = b.items.filter((i) => !i.saves);
  return ask(h("div", {},
    h("p", {}, tr("ui.trash.confirm", { n: b.items.length, size: kb(b.bytes), path: b.path })),
    h("p", { class: "bad" }, tr("ui.trash.for_good")),
    saves.length ? h("p", { class: "warn", id: "trash-saves" }, tr("ui.trash.has_saves", { n: saves.length })) : null,
    h("ul", { class: "small trash-list" }, ...[...saves, ...rest].map(line))), tr("ui.trash.erase"), true);
}

export function trashPanel(): HTMLElement {
  const list = h("div", { id: "trash" });
  const show = async () => {
    list.replaceChildren(h("div", { class: "spinner" }));
    const bins = (await invoke<Bin[]>("trash_view")).filter((b) => b.items.length);
    if (!bins.length) { list.replaceChildren(h("p", { class: "muted" }, tr("ui.trash.none"))); return; }
    list.replaceChildren(...bins.map((b) => h("div", { class: "checkline", "data-bin": b.id },
      h("div", { class: "row" }, h("b", {}, about(b.id)), h("span", { class: "small" }, tr("ui.trash.size", { n: b.items.length, size: kb(b.bytes) })), h("span", { class: "spacer" }),
        btn(tr("ui.modsDialog.open_folder"), () => api.open(b.path)),
        b.canEmpty ? btn(tr("ui.trash.empty"), async () => {
          if (!(await confirmEmpty(b))) return;
          const r = await invoke<{ bytes: number; left: string[] }>("trash_empty", { id: b.id, names: b.items.map((i) => i.name) });
          await show();
          return r.left.length ? tr("ui.trash.left", { size: kb(r.bytes), n: r.left.length, first: r.left[0] }) : tr("ui.trash.emptied", { size: kb(r.bytes) });
        }, "b danger", { "data-empty": b.id }) : null),
      h("div", { class: "muted small mono" }, b.path),
      b.canEmpty ? null : h("div", { class: "muted small" }, tr("ui.trash.by_hand")),
      fold(`trash-${b.id}`, { class: "more-opts sub" }, tr("ui.trash.what"), h("ul", { class: "small trash-list" }, ...b.items.map(line))))));
  };
  return h("div", { class: "panel" },
    h("div", { class: "row" }, h("span", { class: "muted small", style: "flex:1" }, tr("ui.trash.about")), btn(tr("ui.dxcache.show"), show, "b primary", { id: "trash-show" })), list);
}
