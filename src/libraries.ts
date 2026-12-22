// Shared libraries: the panel on Tools, the folder on Options & paths, and what a layer's Files
// tab says about each library. The back end is src-tauri/src/libraries.rs.
import { invoke } from "@tauri-apps/api/core";
import type { FileResult } from "./api";
import { fileLine } from "./files";
import { freeUpDialog } from "./freeup";
import { t as tr } from "./i18n";

type State = "ready" | "missing" | "partial" | "damaged" | "unchecked";
type Placed = "linked" | "copied" | "own" | "blocked" | "waiting";
type LibraryPart = { id: string; label: string; purpose: string; extra: boolean; state: State; canGet: boolean };
type Library = {
  id: string; version: string; label: string; purpose: string; optional: boolean; folder: string; state: State; bytes: number;
  parts: LibraryPart[]; damaged: string[]; usedBy: string[]; wantedBy: string[];
};
type LibrariesView = {
  dir: string; defaultDir: string; custom: boolean; inOneDrive: boolean; outside?: boolean; throughLink: boolean; libraries: Library[];
  layers: { id: string; name: string; shared: number; of: number }[];
};
export type LayerLibrary = { id: string; label: string; purpose: string; from: "shared" | "folder" | "beside" | "none"; folder: string; state: State; placed: Placed | null; components: string[]; setBy: string | null; adds?: boolean };
type FoundLibrary = { library: string; label: string; name: string; path: string; bytes: number };

const call = {
  view: (check: boolean) => invoke<LibrariesView>("libraries_view", { check }),
  find: () => invoke<FoundLibrary[]>("libraries_find"),
  add: (files: string[]) => invoke<{ added: string[]; refused: string[] }>("libraries_add", { files }),
  repair: (id: string, version: string) => invoke<void>("libraries_repair", { id, version }),
  removeUnused: () => invoke<string[]>("libraries_remove_unused"),
  setDir: (path: string, copy: boolean) => invoke<number>("libraries_set_dir", { path, copy }),
  use: (installIds: string[], libraries: string[], on: boolean) => invoke<string[]>("libraries_use", { installIds, libraries, on }),
  replace: (installId: string, library: string) => invoke<void>("libraries_replace", { installId, library }),
};
export const ofLayer = (installId: string) => invoke<LayerLibrary[]>("libraries_layer", { installId });

type Attrs = Record<string, unknown>;
type Kid = Node | string | null | undefined | false;
/** What this file uses of main.ts. */
export type Page = {
  h: (tag: string, attrs?: Attrs, ...kids: Kid[]) => HTMLElement;
  btn: (label: string, onclick: () => unknown, cls?: string, extra?: Attrs) => HTMLElement;
  ask: (text: string, yes?: string) => Promise<boolean>;
  modal: (...kids: Kid[]) => void;
  closeModal: () => void;
  runScript: (file: string, args: string[], after?: () => unknown) => Promise<unknown>;
  pickFolder: (current?: string) => Promise<string | null>;
  pickFiles: (ext?: string[]) => Promise<string[]>;
  open: (path: string) => unknown;
  size: (bytes: number) => string;
  /** Reads the state again and redraws; with a layer, its page as well. */
  reload: (layer?: string) => Promise<unknown>;
};
let page: Page;
export const init = (p: Page) => { page = p; };
const h: Page["h"] = (...a) => page.h(...a);
const btn: Page["btn"] = (...a) => page.btn(...a);

const MARK: Record<State, [string, string]> = { ready: ["ok", "✓"], missing: ["muted", "ℹ"], partial: ["warn", "⚠"], damaged: ["bad", "✗"], unchecked: ["muted", "ℹ"] };
const stateText = (s: State): string => ({
  ready: tr("ui.libs.state_ready"), missing: tr("ui.libs.state_missing"), partial: tr("ui.libs.state_partial"), damaged: tr("ui.libs.state_damaged"), unchecked: tr("ui.libs.state_unchecked"),
})[s];

/** The download script and what it is given, for components that go in the libraries folder. */
export const getArgs = (components: string[], dir: string): [string, string[]] => ["Get-Library.cmd", [components.join(","), dir]];

const notes = (list: string[], done: string) => {
  if (list.length) throw new Error(list.join("\n"));
  return done;
};

// ---------- Tools ----------
let panel: HTMLElement | null = null;

export function toolsPanel(): HTMLElement {
  const box = h("div", { class: "panel", id: "libraries" }, h("div", { class: "spinner" }));
  panel = box;
  void draw(false);
  return box;
}

async function draw(check: boolean) {
  const box = panel;
  if (!box) return;
  if (check) box.replaceChildren(h("div", { class: "spinner" }), h("p", { class: "muted small" }, tr("ui.libs.checking")));
  try {
    const v = await call.view(check);
    box.replaceChildren(...content(v));
  } catch (e) {
    box.replaceChildren(h("p", { class: "bad" }, String(e)));
  }
}
const again = () => draw(false);

function content(v: LibrariesView): Node[] {
  const lacking = (l: Library, extra = false) => l.parts.filter((p) => p.extra === extra && p.canGet && p.state !== "ready").map((p) => p.id);
  const get = (ids: string[]) => { const [script, args] = getArgs(ids, v.dir); return page.runScript(script, args, again); };
  const missing = v.libraries.filter((l) => !l.optional && l.wantedBy.length && l.state !== "ready" && l.state !== "damaged").flatMap((l) => lacking(l));
  const unused = v.libraries.filter((l) => l.bytes && !l.usedBy.length);
  const row = (l: Library) => {
    const [cls, icon] = MARK[l.state];
    const main = lacking(l);
    const extras = l.parts.filter((p) => p.extra);
    const onlyFile = !l.parts.some((p) => p.canGet);
    return h("div", { class: "checkline", "data-library": `${l.id} ${l.version}` },
      h("div", { class: "row" }, h("span", { class: cls }, icon), h("b", {}, l.label), l.optional ? h("span", { class: "badge" }, tr("ui.libs.optional")) : null,
        h("span", { class: "small" }, stateText(l.state), l.bytes ? ` · ${page.size(l.bytes)}` : ""), h("span", { class: "spacer" }),
        l.state === "damaged" ? btn(tr("ui.libs.repair"), async () => {
          if (!await page.ask(tr("ui.libs.repair_ask", { files: l.damaged.join(", ") }), tr("ui.libs.repair"))) return;
          await call.repair(l.id, l.version);
          const now = (await call.view(false)).libraries.find((x) => x.id === l.id && x.version === l.version)!;
          await again();
          const left = lacking(now);
          return left.length ? get(left) : now.state === "ready" ? tr("ui.libs.repaired", { name: l.label }) : tr("ui.libs.repair_add_file");
        }, "b small primary", { "data-repair": l.id })
          : main.length ? btn(tr("ui.libs.get"), () => get(main), "b small", { "data-get": l.id }) : null),
      h("div", { class: "muted small" }, l.purpose),
      ...extras.map((p) => h("div", { class: "row small", "data-part": p.id }, h("span", { class: MARK[p.state][0] }, MARK[p.state][1]), h("span", {}, p.label), h("span", { class: "muted" }, p.state === "ready" ? stateText(p.state) : tr("ui.libs.part_optional")),
        h("span", { class: "spacer" }), p.canGet && p.state === "missing" ? btn(tr("ui.libs.get"), () => get([p.id]), "b small", { "data-get": p.id }) : null)),
      onlyFile && l.state !== "ready" ? h("div", { class: "muted small" }, tr("ui.libs.only_from_file")) : null,
      h("div", { class: "muted small" }, l.usedBy.length ? tr("ui.libs.used_by", { names: l.usedBy.join(", ") }) : l.wantedBy.length ? tr("ui.libs.could_use", { names: l.wantedBy.join(", ") }) : tr("ui.libs.no_layer")));
  };
  const able = v.layers.filter((l) => l.of);
  const own = able.filter((l) => l.shared < l.of);
  return [
    h("p", { class: "muted small" }, tr("ui.libs.about")),
    folderRow(v),
    h("div", { class: "row", style: "margin:8px 0" },
      btn(tr("ui.libs.get_missing"), () => get(missing), "b primary", { id: "libs-get", disabled: !missing.length }),
      btn(tr("ui.libs.find"), findDialog, "b", { id: "libs-find" }),
      btn(tr("ui.libs.add"), async () => {
        const files = await page.pickFiles(["dll"]);
        if (files.length) return added(await call.add(files));
      }, "b", { id: "libs-add" }),
      btn(tr("ui.libs.check"), () => draw(true), "b", { id: "libs-check" }),
      h("span", { class: "spacer" }),
      btn(tr("ui.freeup.open"), () => freeUpDialog(again), "b", { id: "freeup-open" }),
      btn(tr("ui.libs.remove_unused"), async () => {
        if (!await page.ask(tr("ui.libs.remove_ask", { names: unused.map((l) => l.label).join(", "), size: page.size(unused.reduce((a, l) => a + l.bytes, 0)) }), tr("ui.libs.remove_unused"))) return;
        const gone = await call.removeUnused();
        await again();
        return tr("ui.libs.removed", { names: gone.join(", ") });
      }, "b", { id: "libs-unused", disabled: !unused.length })),
    ...v.libraries.map(row),
    h("h4", {}, tr("ui.libs.layers")),
    h("p", { class: "muted small" }, tr("ui.libs.layers_about")),
    ...able.map((l) => h("div", { class: "row", "data-layer-libs": l.id }, h("b", {}, l.name), h("span", { class: "muted small" }, layerText(l.shared, l.of)), h("span", { class: "spacer" }), ...layerButtons(l.id, l.name, l.shared, l.of))),
    own.length > 1 ? h("div", { class: "row", style: "margin-top:8px" }, h("span", { class: "spacer" }), btn(tr("ui.libs.use_all"), async () => {
      if (!await page.ask(tr("ui.libs.use_ask", { names: own.map((l) => l.name).join(", ") }), tr("ui.libs.use"))) return;
      const r = await call.use(own.map((l) => l.id), [], true);
      await page.reload();
      return notes(r, tr("ui.libs.use_done", { names: own.map((l) => l.name).join(", ") }));
    }, "b primary", { id: "libs-use-all" })) : null,
  ].filter(Boolean) as Node[];
}

const layerText = (shared: number, of: number) => (shared === of ? tr("ui.libs.layer_all") : shared ? tr("ui.libs.layer_some", { shared, of }) : tr("ui.libs.layer_none"));

function layerButtons(id: string, name: string, shared: number, of: number, onPage = false): Kid[] {
  const set = (on: boolean) => async () => {
    if (!await page.ask(on ? tr("ui.libs.use_ask", { names: name }) : tr("ui.libs.stop_ask", { name }), on ? tr("ui.libs.use") : tr("ui.libs.stop"))) return;
    const r = await call.use([id], [], on);
    await page.reload(onPage ? id : undefined);
    return notes(r, on ? tr("ui.libs.use_done", { names: name }) : tr("ui.libs.stop_done", { name }));
  };
  return [
    shared ? btn(tr("ui.libs.stop"), set(false), "b small", { "data-stop-sharing": id }) : null,
    shared < of ? btn(tr("ui.libs.use"), set(true), "b small primary", { "data-use-shared": id }) : null,
  ];
}

async function added(r: { added: string[]; refused: string[] }) {
  await again();
  if (r.refused.length) throw new Error(tr("libraries.refused", { names: r.refused.join(", ") }) + (r.added.length ? `\n${tr("ui.libs.added", { names: r.added.join(", ") })}` : ""));
  return r.added.length ? tr("ui.libs.added", { names: r.added.join(", ") }) : tr("ui.libs.added_none");
}

/** Files on this PC that the libraries folder lacks, to copy there. */
async function findDialog() {
  page.modal(h("h2", {}, tr("ui.libs.find_title")), h("div", { class: "spinner" }), h("p", { class: "muted small" }, tr("ui.libs.finding")));
  const found = await call.find().catch((e) => { page.closeModal(); throw e; });
  page.modal(h("h2", {}, tr("ui.libs.find_title")),
    found.length ? h("p", {}, tr("ui.libs.found", { n: found.length, size: page.size(found.reduce((a, f) => a + f.bytes, 0)) })) : h("p", { class: "muted" }, tr("ui.libs.found_none")),
    ...found.map((f) => h("div", { class: "checkline", "data-found-library": f.name }, h("b", {}, f.name), " ", h("span", { class: "muted small" }, f.label, " · ", page.size(f.bytes)), h("div", { class: "muted small" }, f.path))),
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.findDialog.close"), page.closeModal),
      found.length ? btn(tr("ui.libs.copy_found"), async () => {
        const files = [...new Set(found.map((f) => f.path))];
        page.modal(h("h2", {}, tr("ui.libs.find_title")), h("div", { class: "spinner" }), h("p", { class: "muted small" }, tr("ui.libs.copying")));
        try { return await added(await call.add(files)); } finally { page.closeModal(); }
      }, "b primary", { id: "libs-copy-found" }) : null));
}

// ---------- the folder ----------
function folderRow(v: LibrariesView): HTMLElement {
  const bytes = v.libraries.reduce((a, l) => a + l.bytes, 0);
  const move = async (path: string) => {
    const go = (copy: boolean) => async () => {
      page.modal(h("h2", {}, tr("ui.libs.folder")), h("div", { class: "spinner" }), h("p", { class: "muted small" }, tr("ui.libs.copying")));
      try {
        const n = await call.setDir(path, copy);
        await page.reload();
        return tr("ui.libs.folder_set", { n });
      } finally { page.closeModal(); }
    };
    if (!bytes) return go(false)();
    page.modal(h("h2", {}, tr("ui.libs.folder")), h("p", {}, tr("ui.libs.folder_ask", { size: page.size(bytes), to: path || v.defaultDir })),
      h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.ask.cancel"), page.closeModal), btn(tr("ui.libs.folder_only"), go(false), "b", { id: "libs-dir-only" }), btn(tr("ui.libs.folder_copy"), go(true), "b primary", { id: "libs-dir-copy" })));
  };
  return h("div", { class: "libs-folder" },
    h("div", { class: "row" }, h("span", {}, tr("ui.libs.folder")), h("span", { class: "mono small", "data-libs-dir": "" }, v.dir), h("span", { class: "spacer" }),
      btn(tr("ui.libs.open"), () => page.open(v.dir), "b small"),
      v.custom ? btn(tr("ui.libs.folder_default"), () => move(""), "b small", { title: v.defaultDir, "data-libs-default": "" }) : null,
      btn(tr("ui.libs.folder_change"), async () => { const f = await page.pickFolder(v.dir); if (f) return move(f); }, "b small", { "data-libs-change": "" })),
    v.inOneDrive ? h("p", { class: "warn small", "data-libs-onedrive": "" }, tr("ui.libs.onedrive")) : null,
    v.outside ? h("p", { class: "muted small", "data-libs-outside": "" }, tr("ui.libs.outside")) : null,
    v.throughLink ? h("p", { class: "warn small" }, tr("ui.libs.through_link")) : null);
}

/** Options & paths: the folder alone. */
export function folderPanel(): HTMLElement {
  const box = h("div", { class: "panel", id: "libraries-folder" }, h("h3", { style: "margin-top:0" }, tr("ui.libs.title")), h("div", { class: "spinner" }));
  void call.view(false).then((v) => box.lastElementChild!.replaceWith(folderRow(v)), (e) => box.lastElementChild!.replaceWith(h("p", { class: "bad" }, String(e))));
  return box;
}

// ---------- a layer's Files tab ----------
export function layerBar(layer: string, list: LayerLibrary[]): HTMLElement | null {
  if (!list.length) return null;
  const shared = list.filter((l) => l.from === "shared").length;
  const of = list.filter((l) => !l.adds).length;
  return h("div", { class: "row", id: "layer-shared" }, h("span", {}, layerText(shared, of)), h("span", { class: "spacer" }), ...layerButtons(layer, tr("ui.libs.this_layer"), shared, of, true));
}

const setOne = (layer: string, l: LayerLibrary, on: boolean) => async () => {
  if (on && l.adds && !await page.ask(tr("ui.libs.adds_ask", { name: l.label }), tr("ui.libs.use_this"))) return;
  const r = await call.use([layer], [l.id], on);
  await page.reload(layer);
  return notes(r, on ? tr("ui.libs.one_shared", { name: l.label }) : tr("ui.libs.one_own", { name: l.label }));
};

export const shareButton = (layer: string, l: LayerLibrary) => btn(tr("ui.libs.use_this"), setOne(layer, l, true), "b small", { "data-share": l.id, title: l.label });

/** How a shared library stands with this layer, and what can be done about it. */
function sharedLine(layer: string, l: LayerLibrary, get: string[] | null, dir: string): { result: Kid[]; buttons: Kid[] } {
  const placed: Record<Placed, string> = { linked: tr("ui.libs.placed_linked"), copied: tr("ui.libs.placed_copied"), own: tr("ui.libs.placed_own"), blocked: tr("ui.libs.placed_blocked"), waiting: tr("ui.libs.placed_waiting") };
  const bad = l.state !== "ready";
  return {
    result: [h("div", { class: `small${bad ? " warn" : ""}` }, bad ? tr("ui.libs.not_used", { state: stateText(l.state) }) : l.placed ? placed[l.placed] : tr("ui.libs.from_shared", { folder: l.folder })),
    l.setBy ? h("div", { class: "warn small" }, tr("ui.libs.set_by", { name: l.setBy })) : null],
    buttons: [
      bad && get?.length && l.state !== "damaged" ? btn(tr("ui.libs.get"), () => { const [script, args] = getArgs(get, dir); return page.runScript(script, args, () => page.reload(layer)); }, "b small", { "data-get": l.id }) : null,
      l.placed === "blocked" ? btn(tr("ui.files.replace"), async () => {
        if (!await page.ask(tr("ui.libs.replace_ask", { name: l.label }), tr("ui.files.replace"))) return;
        await call.replace(layer, l.id);
        await page.reload(layer);
      }, "b small danger", { "data-replace": l.id }) : null,
      btn(tr("ui.libs.use_own"), setOne(layer, l, false), "b small", { "data-unshare": l.id }),
    ],
  };
}
const fromShared = (dir: string): Kid[] => [tr("ui.files.from_shared"), h("div", { class: "muted" }, dir)];

/** A component of the Files tab whose library this layer has shared. */
export function sharedRow(layer: string, l: LayerLibrary, r: FileResult): HTMLElement {
  const [cls, icon] = MARK[l.state];
  return fileLine({ id: { "data-component": r.component }, cls, icon, label: r.label, required: r.required, purpose: r.purpose, from: fromShared(l.folder), ...sharedLine(layer, l, [r.component], r.sharedFrom ?? "") });
}

/** Libraries of the layer that have no row of their own there. */
export function otherRows(layer: string, list: LayerLibrary[], files: FileResult[]): HTMLElement[] {
  const dir = files.find((f) => f.sharedFrom)?.sharedFrom ?? "";
  return list.filter((l) => !files.some((f) => l.components.includes(f.component))).map((l) => fileLine({
    id: { "data-layer-library": l.id }, cls: MARK[l.state][0], icon: MARK[l.state][1], label: l.label, purpose: l.purpose,
    ...(l.from === "shared" ? { from: fromShared(l.folder), ...sharedLine(layer, l, null, dir) }
      : { from: [l.from === "folder" ? tr("ui.files.from_own") : l.from === "beside" ? tr("ui.files.from_beside") : "–", h("div", { class: "muted" }, l.folder)], result: [stateText(l.state), l.adds ? h("div", { class: "muted small", "data-adds": l.id }, tr("ui.libs.adds")) : null], buttons: [shareButton(layer, l)] }),
  }));
}
