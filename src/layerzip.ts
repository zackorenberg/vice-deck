// Layers → Import a zip: unpacks a downloaded release into a folder of its own, then finds the
// layer in it as "Detect from a folder" does.
import { listen } from "@tauri-apps/api/event";
import { api, type Detected } from "./api";
import { t as tr } from "./i18n";
import { btn, closeModal, field, h, kb, modal, pathInput, pickFile, toast } from "./ui";

let onProgress: ((done: number, total: number, file: string) => void) | null = null;
void listen<{ done: number; total: number; folder: string }>("unpack-progress", (ev) => onProgress?.(ev.payload.done, ev.payload.total, ev.payload.folder));

export async function importZip(found: (f: Detected[]) => void) {
  const zip = await pickFile(undefined, ["zip"]);
  if (!zip) return;
  const c = await api.layerZipInspect(zip);
  let folder = c.folder;
  const name = h("input", { id: "zip-name", value: c.name }) as HTMLInputElement;
  const bar = h("div", { style: "width:0%" });
  const status = h("div", { class: "muted small", id: "zip-status" });
  const progress = h("div", { hidden: true }, h("div", { class: "bar", style: "margin:10px 0 4px" }, bar), status);
  const go = btn(tr("ui.layerZip.import"), async () => {
    go.setAttribute("disabled", "");
    progress.hidden = false;
    onProgress = (done, total, file) => {
      bar.style.width = `${total ? (done / total) * 100 : 100}%`;
      status.textContent = tr("ui.layerZip.unpacking", { file });
    };
    try {
      const dir = await api.layerZipUnpack(zip, folder, name.value);
      const layers = await api.findInstalls(dir);
      // A zip can hold the layer one folder down, as plain "Larp": the new folder's name tells which.
      if (layers.length === 1 && !/\d/.test(layers[0].install.name)) layers[0].install.name = name.value.trim();
      if (document.body.contains(go)) closeModal();
      found(layers);
      toast(tr("ui.layerZip.unpacked", { dir }));
    } catch (e) {
      go.removeAttribute("disabled");
      progress.hidden = true;
      toast(String(e), true);
    } finally {
      onProgress = null;
    }
  }, "b primary", { id: "zip-import" });
  modal(h("h2", {}, tr("ui.layerZip.title")),
    h("p", { id: "zip-holds" }, tr("ui.layerZip.holds", { exes: c.exes.join(", "), n: c.files, size: kb(c.bytes) })),
    field(tr("ui.layerZip.folder"), ...pathInput(folder, (v) => (folder = v))), field(tr("ui.layerZip.name"), name),
    h("p", { class: "muted small" }, tr("ui.layerZip.about")), progress,
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.ask.cancel"), closeModal), go));
}
