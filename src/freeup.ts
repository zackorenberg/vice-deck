// Free up space: the layers' own copies of files the shared libraries have, listed and moved to
// the Recycle Bin. The back end is src-tauri/src/freeup.rs.
import { invoke } from "@tauri-apps/api/core";
import { t as tr } from "./i18n";
import { ask, btn, closeModal, fold, h, kb, modal } from "./ui";

type Extra = { path: string; library: string; label: string; bytes: number; layers: string[]; link: boolean; outside: boolean };
type Plan = { extras: Extra[]; waiting: { id: string; name: string; files: number; bytes: number }[] };
type Freed = { files: number; bytes: number; left: string[] };

const sum = (v: Extra[]) => v.reduce((a, x) => a + x.bytes, 0);

/** One line to tick for each library of each layer. */
function groups(v: Extra[]): Extra[][] {
  const by = new Map<string, Extra[]>();
  for (const x of v) {
    const k = JSON.stringify([x.layers, x.label, x.outside, x.link]);
    by.set(k, [...(by.get(k) ?? []), x]);
  }
  return [...by.values()].sort((a, b) => Number(a[0].outside) - Number(b[0].outside) || sum(b) - sum(a));
}

const wait = (text: string) => modal(h("h2", {}, tr("ui.freeup.title")), h("div", { class: "spinner" }), h("p", { class: "muted small" }, text));

/** `after`: draws the page behind it again. */
export async function freeUpDialog(after: () => unknown) {
  wait(tr("ui.freeup.looking"));
  const plan = await invoke<Plan>("freeup_view").catch((e) => { closeModal(); throw e; });
  const rows = groups(plan.extras).map((files) => {
    const [x] = files;
    // What other programs may read is only taken when it is ticked by hand.
    const box = h("input", { type: "checkbox", checked: !x.outside, onchange: () => count() }) as HTMLInputElement;
    const el = h("div", { class: "checkline", "data-freeup": `${x.layers.join(", ")}: ${x.label}` },
      h("label", { class: "row" }, box, h("b", {}, x.layers.join(", ")), h("span", {}, x.label), h("span", { class: "small" }, tr("ui.freeup.files", { n: files.length, size: kb(sum(files)) }))),
      x.outside ? h("div", { class: "warn small" }, tr("ui.freeup.outside")) : null,
      x.link ? h("div", { class: "muted small" }, tr("ui.freeup.link")) : null,
      fold(`freeup-${files[0].path}`, { class: "more-opts sub" }, tr("ui.trash.what"), h("ul", { class: "small trash-list" }, ...files.map((f) => h("li", {}, h("span", { class: "mono" }, f.path), ` · ${kb(f.bytes)}`)))));
    return { files, box, el };
  });
  const ticked = () => rows.filter((r) => r.box.checked).flatMap((r) => r.files);
  const total = h("span", { id: "freeup-total" });
  const go = btn(tr("ui.freeup.go"), async () => {
    const files = ticked();
    if (!await ask(h("div", {}, h("p", {}, tr("ui.freeup.ask", { n: files.length, size: kb(sum(files)) })), h("p", { class: "muted small" }, tr("ui.freeup.ask_back"))), tr("ui.freeup.move"))) return;
    wait(tr("ui.freeup.moving"));
    const r = await invoke<Freed>("freeup_move", { paths: files.map((f) => f.path) }).catch((e) => { closeModal(); throw e; });
    closeModal();
    void after();
    const done = tr("ui.freeup.done", { n: r.files, size: kb(r.bytes) });
    if (r.left.length) throw new Error([r.files ? done : "", tr("ui.freeup.left", { n: r.left.length }), ...r.left].filter(Boolean).join("\n"));
    return done;
  }, "b primary", { id: "freeup-go" }) as HTMLButtonElement;
  function count() {
    const files = ticked();
    total.textContent = tr("ui.freeup.total", { n: files.length, size: kb(sum(files)) });
    go.disabled = !files.length;
  }
  count();
  modal(h("h2", {}, tr("ui.freeup.title")),
    rows.length ? h("p", {}, tr("ui.freeup.about")) : h("p", { class: "muted" }, tr("ui.freeup.none")),
    ...rows.map((r) => r.el),
    ...plan.waiting.map((w) => h("p", { class: "muted small", "data-freeup-waiting": w.id }, tr("ui.freeup.waiting", { name: w.name, size: kb(w.bytes) }))),
    h("div", { class: "row" }, rows.length ? total : null, h("span", { class: "spacer" }), btn(tr("ui.findDialog.close"), closeModal), rows.length ? go : null));
}
