// What every page is built from: elements, buttons, messages, dialogs, file pickers, folds and the
// forms that keep what was typed. Nothing here knows about players or layers.
import { open as pick } from "@tauri-apps/plugin-dialog";
import { api } from "./api";
import { t as tr } from "./i18n";

// ---------- tiny DOM helper ----------
export type Attrs = Record<string, unknown>;
export type Kid = Node | string | null | undefined | false;
export function h(tag: string, attrs: Attrs = {}, ...kids: Kid[]): HTMLElement {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v === undefined || v === null || v === false) continue;
    if (k.startsWith("on")) el.addEventListener(k.slice(2), v as EventListener);
    else if (k === "class") el.className = String(v);
    else if (k === "value") (el as HTMLInputElement).value = String(v);
    else if (k === "checked") (el as HTMLInputElement).checked = Boolean(v);
    else if (k === "selected") (el as HTMLOptionElement).selected = Boolean(v);
    else el.setAttribute(k, v === true ? "" : String(v));
  }
  for (const c of kids) if (c !== null && c !== undefined && c !== false) el.append(c);
  return el;
}
export const btn = (label: string, onclick: () => unknown, cls = "b", extra: Attrs = {}) =>
  h("button", { class: cls, onclick: () => void run(onclick), ...extra }, label);
export const field = (label: string, input: HTMLElement, after?: HTMLElement) =>
  h("label", { class: "f" }, h("span", {}, label), input, after ?? h("span"));
export const copyOf = (name: string) => tr("ui.common.copy_of", { name });
export const pct = (p: number | null | undefined) => (p === null || p === undefined ? "?" : `${p.toFixed(1)} %`);
export const mins = (s: number) => (s >= 3600 ? tr("ui.mins.h_min", { v0: Math.floor(s / 3600), v1: Math.floor((s % 3600) / 60) }) : tr("ui.mins.min_s", { v0: Math.floor(s / 60), v1: s % 60 }));

export function toast(text: string, err = false) {
  document.querySelector(".toast")?.remove();
  const t = h("div", { class: `toast${err ? " err" : ""}`, onclick: () => t.remove() }, text);
  document.body.append(t);
  if (!err) setTimeout(() => t.remove(), 6000);
}

export async function run(f: () => unknown) {
  try {
    const r = await f();
    if (typeof r === "string" && r) toast(r);
  } catch (e) {
    toast(String(e), true);
  }
}

/** What to do when a script started from here ends, by its file name. */
export const scriptDone: Record<string, (() => unknown)[]> = {};

/**
 * The one way Vice Deck runs a download script: shows the exact script, command and folder, says
 * it will reach the internet, and runs it only on Run. `after` runs when the script's window closes.
 */
export async function runScript(file: string, args: string[] = [], after?: () => unknown) {
  const p = await api.scriptPlan(file, args);
  const ok = await new Promise<boolean>((resolve) => {
    const done = (v: boolean) => { hideDialog(bg); resolve(v); };
    const go = btn(tr("ui.script.run"), () => done(true), "b primary", { id: "script-run" });
    const bg = h("div", { class: "modal-bg ask", id: "script-dialog", onclick: (e: Event) => { if (e.target === bg) done(false); } },
      h("div", { class: "modal", ...DIALOG, onkeydown: (e: KeyboardEvent) => { if (e.key === "Escape") { e.stopPropagation(); done(false); } } },
        h("h2", {}, tr("ui.script.title", { file: p.file })),
        h("p", { class: "warn", id: "script-internet" }, tr("ui.script.internet")),
        h("div", { class: "muted small" }, tr("ui.script.script")), h("pre", { class: "small", id: "script-path" }, p.script),
        h("div", { class: "muted small" }, tr("ui.script.command")), h("pre", { class: "small", id: "script-command" }, p.command),
        h("div", { class: "muted small" }, tr("ui.script.folder")), h("pre", { class: "small" }, p.dir),
        h("p", { class: "muted small" }, tr("ui.script.window")),
        h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.ask.cancel"), () => done(false), "b", { id: "script-cancel" }), go)));
    showDialog(bg);
    go.focus();
  });
  if (!ok) return;
  const r = await api.runScript(p.file, args);
  if (after) (scriptDone[p.file] ??= []).push(after);
  return r;
}

/** Yes/no in the launcher's own style; stacks above an open dialog without closing it. `forGood`:
 *  yes can't be undone, so it is red and Enter alone cancels. */
export function ask(text: string | Node, yes = tr("ui.ask.ok"), forGood = false): Promise<boolean> {
  return new Promise((resolve) => {
    const done = (v: boolean) => { hideDialog(bg); resolve(v); };
    const ok = btn(yes, () => done(true), forGood ? "b danger" : "b primary");
    const no = btn(tr("ui.ask.cancel"), () => done(false));
    const bg = h("div", { class: "modal-bg ask", onclick: (e: Event) => { if (e.target === bg) done(false); } },
      h("div", { class: "modal small-modal", ...DIALOG, onkeydown: (e: KeyboardEvent) => { if (e.key === "Escape") { e.stopPropagation(); done(false); } } },
        typeof text === "string" ? h("p", {}, text) : text, h("div", { class: "row" }, h("span", { class: "spacer" }), no, ok)));
    showDialog(bg);
    (forGood ? no : ok).focus();
  });
}

/** Asks for a line of text in the launcher's own style; null = cancelled. Stacks above an open dialog. */
export function askText(text: string, value = "", yes = tr("ui.ask.ok")): Promise<string | null> {
  return new Promise((resolve) => {
    const done = (v: string | null) => { hideDialog(bg); resolve(v); };
    const input = h("input", { value, "aria-label": text, style: "width:100%", onkeydown: (e: KeyboardEvent) => { if (e.key === "Enter") { e.preventDefault(); done(input.value); } } }) as HTMLInputElement;
    const bg = h("div", { class: "modal-bg ask", id: "ask-text", onclick: (e: Event) => { if (e.target === bg) done(null); } },
      h("div", { class: "modal small-modal", ...DIALOG, onkeydown: (e: KeyboardEvent) => { if (e.key === "Escape") { e.stopPropagation(); done(null); } } },
        h("p", {}, text), input, h("div", { class: "row", style: "margin-top:12px" }, h("span", { class: "spacer" }), btn(tr("ui.ask.cancel"), () => done(null)), btn(yes, () => done(input.value), "b primary"))));
    showDialog(bg);
    input.focus();
    input.select();
  });
}

export const DIALOG = { role: "dialog", "aria-modal": "true", tabindex: "-1" };
/** What had the keyboard before each open dialog, to give it back. */
export const focusBefore = new WeakMap<Element, Element | null>();
/** Only the dialog on top takes the mouse and the keyboard. */
export function topDialog() {
  const open = [...document.querySelectorAll<HTMLElement>(".modal-bg")].sort((a, b) => Number(a.classList.contains("ask")) - Number(b.classList.contains("ask")));
  for (const el of [document.getElementById("app")!, ...open]) el.inert = open.length > 0 && el !== open[open.length - 1];
}
export function showDialog(bg: HTMLElement) {
  focusBefore.set(bg, document.activeElement);
  document.body.append(bg);
  topDialog();
  bg.querySelector<HTMLElement>(".modal")?.focus({ preventScroll: true });
}
export function hideDialog(bg: Element | null) {
  if (!bg) return;
  const was = focusBefore.get(bg) as HTMLElement | null | undefined;
  bg.remove();
  topDialog();
  // The page may have been drawn again since: the same button is found by its id.
  (was?.isConnected ? was : was?.id ? document.getElementById(was.id) : null)?.focus({ preventScroll: true });
}

/** True while a native file dialog is open: its closing refocuses the window, which must not re-render a form. */
export let picking = false;
export async function pickFolder(current?: string) {
  picking = true;
  try {
    const r = await pick({ directory: true, defaultPath: current || undefined });
    return typeof r === "string" ? r : null;
  } finally {
    setTimeout(() => (picking = false), 500);
  }
}
export async function pickFile(current?: string, ext?: string[]) {
  picking = true;
  try {
    const r = await pick({ directory: false, defaultPath: current || undefined, filters: ext ? [{ name: ext.join(", "), extensions: ext }] : undefined });
    return typeof r === "string" ? r : null;
  } finally {
    setTimeout(() => (picking = false), 500);
  }
}
export async function pickFiles(ext?: string[]) {
  picking = true;
  try {
    const r = await pick({ directory: false, multiple: true, filters: ext ? [{ name: ext.join(", "), extensions: ext }] : undefined });
    return Array.isArray(r) ? r : typeof r === "string" ? [r] : [];
  } finally {
    setTimeout(() => (picking = false), 500);
  }
}
export function pathInput(value: string, onchange: (v: string) => void, file = false, ext?: string[], live = false): [HTMLElement, HTMLElement] {
  const i = h("input", { value, onchange: () => onchange(i.value), ...(live ? { oninput: () => onchange(i.value) } : {}) }) as HTMLInputElement;
  const b = btn("…", async () => {
    const p = file ? await pickFile(i.value, ext) : await pickFolder(i.value);
    if (p) {
      i.value = p;
      onchange(p);
    }
  });
  return [i, b];
}

export function modal(...kids: Kid[]) {
  closeModal();
  const bg = h("div", { class: "modal-bg", onclick: (e: Event) => { if (e.target === bg) closeModal(); } }, h("div", { class: "modal", ...DIALOG }, ...kids));
  showDialog(bg);
}
export function closeModal() {
  hideDialog(document.querySelector(".modal-bg:not(.ask)"));
}

// ---------- forms ----------
/** What each form holds, by name. An edited form keeps its values through any redraw (another
 *  panel's Save, a change elsewhere, coming back to the window) until it is saved. */
export const forms = new Map<string, { base: string; d: object }>();
export function form<T extends object>(name: string, fresh: T): T {
  const f = forms.get(name);
  if (f && JSON.stringify(f.d) !== f.base) return f.d as T;
  const d = structuredClone(fresh);
  forms.set(name, { base: JSON.stringify(fresh), d });
  return d;
}
export const formSaved = (name: string) => forms.delete(name);

/** Folds (<details>) that are open, by name: a fold stays open across the re-render that a change
 * made inside it causes. Every fold goes through fold(). */
export const openFolds = new Set<string>();
export function fold(name: string, attrs: Attrs, summary: string, ...body: Kid[]) {
  return h("details", { ...attrs, "data-fold": name, open: openFolds.has(name), ontoggle: (e: Event) => { if ((e.target as HTMLDetailsElement).open) openFolds.add(name); else openFolds.delete(name); } },
    h("summary", {}, summary), ...body);
}

export const kb = (b: number) => (b >= 2 ** 30 ? tr("ui.unit.gb", { n: (b / 2 ** 30).toFixed(1) }) : b >= 2 ** 20 ? tr("ui.unit.mb", { n: (b / 2 ** 20).toFixed(0) }) : tr("ui.unit.kb", { n: b ? Math.max(1, Math.round(b / 1024)) : 0 }));
