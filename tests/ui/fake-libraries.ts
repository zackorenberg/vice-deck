// The shared libraries' side of the fake back end: two libraries and one layer that can use them.
import type { InstallFiles } from "../../src/api";

export function fakeLibraries(files: InstallFiles) {
  const dlss = { id: "dlss", version: "310.9.16", label: "NVIDIA DLSS", purpose: "Upscaling.", optional: false, folder: "C:\\L\\libraries\\dlss\\310.9.16", state: "missing", bytes: 0, damaged: [] as string[] };
  const d3d12 = { id: "d3d12", version: "1.620.2", label: "Agility SDK", purpose: "Required.", optional: false, folder: "C:\\L\\libraries\\d3d12\\1.620.2", state: "ready", bytes: 6_000_000, damaged: [] as string[] };
  const lib = {
    dir: "C:\\L\\libraries", inOneDrive: false, outside: false, shared: [] as string[], placed: "waiting", dlss, d3d12,
    names: { dlss: "DLSS", d3d12: "D3D12" } as Record<string, string>,
  };
  const all = () => [d3d12, dlss];
  const who = (id: string) => (lib.shared.includes(id) ? ["VODKA 0.7.0"] : []);
  const view = () => ({
    dir: lib.dir, defaultDir: "C:\\L\\libraries", custom: lib.dir !== "C:\\L\\libraries", inOneDrive: lib.inOneDrive, outside: lib.outside, throughLink: false,
    libraries: all().map((l) => ({ ...l, parts: [{ id: lib.names[l.id], label: l.label, purpose: l.purpose, extra: false, state: l.state, canGet: true }], usedBy: who(l.id), wantedBy: ["VODKA 0.7.0"] })),
    layers: [{ id: "vodka-070", name: "VODKA 0.7.0", shared: lib.shared.length, of: 2 }],
  });
  const handle = (cmd: string, a: Record<string, unknown>): unknown => {
    switch (cmd) {
      case "libraries_view": return structuredClone(view());
      case "libraries_layer": return all().map((l) => {
        const shared = lib.shared.includes(l.id);
        return { id: l.id, label: l.label, purpose: l.purpose, from: shared ? "shared" : "beside", folder: shared ? l.folder : `D:\\vodka\\${l.id}`, state: l.state, placed: shared && l.id === "d3d12" ? lib.placed : null, components: [lib.names[l.id]], setBy: null };
      });
      case "libraries_find": return dlss.state === "ready" ? [] : [{ library: "dlss", label: "NVIDIA DLSS", name: "nvngx_dlss.dll", path: "D:\\other\\dlss\\nvngx_dlss.dll", bytes: 50_000_000 }];
      case "libraries_add": Object.assign(dlss, { state: "ready", bytes: 50_000_000 }); return { added: ["nvngx_dlss.dll"], refused: [] };
      case "libraries_repair": Object.assign(a.id === "dlss" ? dlss : d3d12, { state: "ready", damaged: [] }); return null;
      case "libraries_remove_unused": { const gone = all().filter((l) => l.bytes && !who(l.id).length); for (const l of gone) Object.assign(l, { state: "missing", bytes: 0 }); return gone.map((l) => l.label); }
      case "libraries_set_dir": lib.dir = (a.path as string) || "C:\\L\\libraries"; return a.copy ? 3 : 0;
      case "libraries_use": {
        const ids = (a.libraries as string[]).length ? (a.libraries as string[]) : ["d3d12", "dlss"];
        lib.shared = a.on ? [...new Set([...lib.shared, ...ids])] : lib.shared.filter((x) => !ids.includes(x));
        for (const f of files.files) f.sharedFrom = lib.shared.some((x) => lib.names[x] === f.component) ? lib.dir : "";
        return [];
      }
      case "libraries_replace": lib.placed = "linked"; return null;
    }
    return undefined;
  };
  return { lib, handle };
}
