// The settings a player has of its own, or a preset wrote: before, now, and where each comes from.
import { t as tr } from "./i18n";
import { btn, h, type Kid } from "./ui";

export type Change = { key: string; label: string; before: string | undefined; now: string; from: string; back: () => Promise<unknown> };

/** Unset and "default" are the same thing to a layer. */
export const differs = (c: { before: string | undefined; now: string }) => (c.before ?? "default") !== c.now;
const text = (v: string | undefined) => (v === undefined || v === "default" ? tr("ui.source.default") : v);

/** What choosing something would change, one line each, for a tooltip. */
export function changeLines(list: { label: string; before: string | undefined; now: string }[], most = 12): string {
  const real = list.filter(differs);
  if (!real.length) return tr("ui.changes.none");
  return [...real.slice(0, most).map((c) => tr("ui.changes.line", { label: c.label, before: text(c.before), now: text(c.now) })),
    ...(real.length > most ? [tr("ui.changes.more", { n: real.length - most })] : [])].join("\n");
}

export const changesTable = (rows: Change[]): HTMLElement => h("table", { class: "changes" },
  h("thead", {}, h("tr", {}, ...[tr("ui.changes.setting"), tr("ui.changes.before"), tr("ui.changes.now"), tr("ui.changes.from"), ""].map((x) => h("th", {}, x)))),
  h("tbody", {}, ...rows.map((c): Kid => h("tr", { "data-change": c.key, class: differs(c) ? "" : "muted" },
    h("td", {}, c.label, c.label === c.key ? null : h("div", { class: "muted small" }, c.key)),
    h("td", {}, text(c.before)), h("td", {}, differs(c) ? h("b", {}, text(c.now)) : tr("ui.changes.same")), h("td", { class: "small" }, c.from),
    h("td", {}, btn(tr("ui.changes.put_back"), c.back, "b small"))))));
