// The new-layer form's list of variables that the layer's own .cmd files set. The files are only
// read; a tick puts the line in the layer's extra environment.
import type { Detected } from "./api";
import { t as tr } from "./i18n";
import type { Helpers } from "./typefiles";

const nameOf = (line: string) => line.split("=")[0].trim().toUpperCase();

export function cmdVars({ h, btn }: Helpers, f: Detected): HTMLElement | null {
  const vars = f.vars ?? [], unread = f.unread ?? [];
  if (!vars.length && !unread.length) return null;
  const d = f.install;
  const files = [...new Set([...vars, ...unread].map((v) => v.file))];
  const boxes: { box: HTMLInputElement; line: string }[] = [];
  const set = (name: string, value: string, on: boolean) => {
    // One value for each name: ticking another file's value replaces it.
    d.extraEnv = d.extraEnv.filter((l) => l.trim() && nameOf(l) !== name.toUpperCase());
    if (on) d.extraEnv.push(`${name}=${value}`);
  };
  const show = () => boxes.forEach(({ box, line }) => (box.checked = d.extraEnv.includes(line)));
  const file = (name: string) => {
    const mine = vars.filter((v) => v.file === name), odd = unread.filter((u) => u.file === name);
    return h("div", { "data-cmd-file": name },
      h("div", { class: "row small" }, h("b", { class: "mono" }, name), h("span", { class: "spacer" }),
        mine.length > 1 ? btn(tr("ui.cmdVars.tick_all"), () => { mine.forEach((v) => set(v.name, v.value, true)); show(); }, "b small") : null),
      ...mine.map((v) => {
        const box = h("input", { type: "checkbox", onchange: (e: Event) => { set(v.name, v.value, (e.target as HTMLInputElement).checked); show(); } }) as HTMLInputElement;
        boxes.push({ box, line: `${v.name}=${v.value}` });
        return h("label", { class: "check small", style: "display:flex;gap:8px;margin:2px 0", "data-cmd-var": v.name }, box, h("span", { class: "mono" }, `${v.name}=${v.value}`));
      }),
      ...odd.map((u) => h("div", { class: "warn small", "data-cmd-unread": String(u.line) }, tr("ui.cmdVars.not_understood", { line: u.line }), " ", h("span", { class: "mono" }, u.text))));
  };
  const el = h("div", { id: "cmd-vars" }, h("div", { class: "small" }, h("b", {}, tr("ui.cmdVars.title"))),
    h("p", { class: "muted small" }, tr("ui.cmdVars.about")), ...files.map(file));
  show();
  return el;
}
