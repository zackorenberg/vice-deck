// A fake back end: the answers the UI tests need, kept in memory.
import type { AppView, Check, CheckInfo, InstallFiles, Kind, ModsView, Player, PrepareStatus, Profile, ReshadeProfile, RunInfo } from "../../src/api";
import { fakeLibraries } from "./fake-libraries";

const option = (key: string, label: string, env: string | null, choices: [string, string, string | null][]) => ({
  key, label, about: `${label} (test)`, env, choices: choices.map(([value, l, e]) => ({ value, label: l, env: e, gameArgs: value === "skip" ? ["-skipToIIS"] : [] })),
});

export const vodka: Kind = {
  label: "VODKA",
  translate: ["prepare-shaders", "{gameDir}", "{prepareArgs}"],
  prepareModes: { full: ["--pipelines"], balanced: ["--prepare-mode", "balanced"], fast: [] },
  launchOptions: [
    option("resolution", "Resolution", "LARP_RESOLUTION", [["2560x1440", "2560 × 1440", "2560x1440"], ["1920x1080", "1920 × 1080", "1920x1080"]]),
    option("dlss_preset", "DLSS preset", "LARP_DLSS_PRESET", [["K", "K", "K"], ["J", "J", "J"]]),
    option("skip_intro", "Intro movies", null, [["skip", "Skipped", null], ["play", "Played", null]]),
    option("dlss5", "DLSS 5 (experimental)", null, [["on", "On", null], ["off", "Off", null]]),
  ],
  mods: { dirEnv: "LARP_MODS_DIR", offEnv: "LARP_NO_MODS" },
  qualityPresets: [
    { id: "max-fps", label: "Max FPS", about: "Fast.", settings: { upscaler_mode: "performance", draw_scale: "50%" }, settingsNvidia: { upscaler: "dlss" }, settingsOther: { upscaler: "fsr" } },
    { id: "performance", label: "Performance", about: "Smooth.", settings: { upscaler_mode: "balanced", draw_scale: "70%" }, settingsNvidia: { upscaler: "dlss" }, settingsOther: { upscaler: "fsr" } },
    { id: "balanced", label: "Balanced", about: "Mix.", settings: { upscaler_mode: "quality", draw_scale: "80%" }, settingsNvidia: { upscaler: "dlss" }, settingsOther: { upscaler: "fsr" } },
    { id: "quality", label: "Quality", about: "Sharp.", settings: { upscaler_mode: "quality", draw_scale: "100%" }, settingsNvidia: { upscaler: "dlss" }, settingsOther: { upscaler: "fsr" } },
  ],
  play: ["run", "{gameExe}", "--execute"],
  pipelineLibrary: true,
  settingsList: { how: "short-start" },
  preloadModes: [
    { id: "setup", label: "Full setup", about: "Translate, then warm.", steps: ["translate:balanced", "preload"], recommended: true },
    { id: "warm", label: "Warm pipelines", about: "Warm only.", steps: ["preload"] },
  ],
};

export const CHECKS: CheckInfo[] = [
  { id: "gpu", title: "Graphics card", about: "Which card.", admin: false },
  { id: "pagefile", title: "Windows pagefile", about: "Pagefile.", admin: true },
  { id: "nvprofile", title: "NVIDIA shader cache profile", about: "Heap.", admin: true },
  { id: "hags", title: "Hardware-accelerated GPU scheduling", about: "HAGS.", admin: true },
  { id: "gamefiles", title: "Game files", about: "Files.", admin: false },
];

const check = (id: string, status: Check["status"], detail: string, fix: string | null = null): Check => ({
  id, title: CHECKS.find((c) => c.id === id)?.title ?? id, status, detail, fix, admin: CHECKS.find((c) => c.id === id)?.admin ?? false, reboot: id === "pagefile" || id === "hags",
});

export type Fake = ReturnType<typeof fakeState>;
const emitLater = (e: string, p: unknown) => new Promise<void>((r) => setTimeout(async () => { await (window as unknown as { __emit: (e: string, p: unknown) => Promise<void> }).__emit(e, p); r(); }, 30));

export function fakeState() {
  const player: Player = {
    id: "zac", name: "Zac", color: "#4f8cff", profile: "", overrides: {}, install: "", console: "", locked: false, created: "", lastPlayed: "",
    lastSummary: "", pinnedBackups: [], notes: {}, pinnedSaves: [], syncId: "", copyToSaveManager: false, syncLarpFolder: false, options: {}, mods: "",
  };
  const state: AppView = {
    version: "1.0.0-rc.1", root: "C:\\L", exeDir: "C:\\L", portable: true,
    config: {
      installs: [{ id: "vodka-070", name: "VODKA 0.7.0", kind: "vodka", exe: "D:\\vodka\\vodka.exe", cacheDir: "D:\\cache", shaderReplace: "", dlssPath: "", streamlineDir: "", sdlPath: "", console: "", extraEnv: [], options: { resolution: "2560x1440" } }],
      defaultInstall: "vodka-070", gameDir: "D:\\game", gameExeName: "game_scarlett_master.exe", playersRoot: "players", backupKeep: 10, currentPlayer: "zac",
      defaultProfile: "", saveManagerDir: "", theme: "dark", syncFolder: "", machineName: "PC", showFps: true, minimizeWhilePlaying: false, checksBeforePlay: {}, findInstallsWider: false,
    },
    players: [{ player, percent: 35.6, mission: "Afternoon Delight", chapter: "Chapter 2", saves: 2, dataDir: "C:\\L\\players\\zac\\data", sync: null }],
    profiles: [], reshadeProfiles: [], installs: [], kinds: ["vodka"], kindDefs: { vodka }, running: null, runningLayers: [], gameExeFound: true,
  };
  state.installs = state.config.installs.map((install) => ({ install, problems: [], warnings: ["Cache folder is inside D:\\vodka (holds .larp-root). Fine for a release or portable layer; a source build would refuse it."], sharesCacheWith: [], hasSchema: true, dlss5: "" }));
  // What the checks return; tests change these.
  const results: Record<string, Check> = {
    gpu: check("gpu", "ok", "NVIDIA GeForce RTX 5070 Ti · 16 GB video memory"),
    pagefile: check("pagefile", "bad", "Fixed and small (up to 4 GB).", "Set to System Managed"),
    nvprofile: check("nvprofile", "warn", "At the driver's 512 MB default.", "Apply NVIDIA profile"),
    hags: check("hags", "ok", "On."),
    gamefiles: check("gamefiles", "ok", "The files the game checks at start are there."),
  };
  const files: InstallFiles = {
    installName: "VODKA 0.7.0", scriptsDir: "C:\\L\\scripts",
    game: check("gamefiles", "ok", "There."), shaders: check("shaders", "warn", "No shader-replace folder is set."),
    files: [
      { component: "D3D12", label: "Agility SDK", purpose: "Required.", folder: "D:\\vodka\\D3D12", required: true, status: "ok", detail: "Verified.", missing: [], different: [], script: "Get-D3D12.cmd" },
      { component: "DLSS", label: "DLSS", purpose: "DLSS.", folder: "D:\\vodka\\dlss", required: false, status: "info", detail: "Not installed.", missing: ["nvngx_dlss.dll"], different: [], script: "Get-DLSS.cmd" },
    ],
  };
  const mods: ModsView = {
    supported: true, playerFolders: true, installName: "VODKA 0.7.0", installDir: "D:\\vodka\\mods", playerDir: "C:\\L\\players\\zac\\mods", mode: "",
    installFiles: [{ name: "ViceHook.dll", enabled: true, bytes: 204800, kind: "dll", loadedByLayer: true }, { name: "fov.asi", enabled: false, bytes: 4096, kind: "asi", loadedByLayer: false }],
    playerFiles: [], alsoLoaded: [], notes: ["VISE is installed beside the exe. It loads through its own xinput1_4.dll, not through these folders, so Mods: None doesn't stop it; use the switch here."], vise: "on",
  };
  const run = (mode: string): RunInfo => ({ pid: 4242, mode, installId: "vodka-070", installName: "VODKA 0.7.0", playerId: "zac", started: "", log: "C:\\L\\run.log", command: "vodka.exe run", live: true });
  let beforePlay: Check[] = [];
  // What Prepare says of the layer; tests change it.
  const prepared: PrepareStatus = { state: "none", choice: "", date: "", changed: [], two: true, noDrawn: false, notes: [] };
  // What Show command answers besides the layer's own lines.
  const preview: { vars: { name: string; value: string; from: string }[]; problems: string[] } = { vars: [], problems: [] };
  const trash = [
    { id: "launcher", path: "C:\\L\\_to_delete", canEmpty: true, bytes: 5_000_000, items: [
      { name: "old-mod.dll-20261201", bytes: 4_000_000, folder: false, saves: false }, { name: "saves-20261202", bytes: 1_000_000, folder: true, saves: true }] },
    { id: "larp", path: "C:\\Users\\z\\AppData\\Local\\larp\\_to_delete", canEmpty: false, bytes: 100, items: [{ name: "saves-1", bytes: 100, folder: true, saves: true }] },
  ];
  const extra = (path: string, label: string, bytes: number, over = {}) => ({ path, library: label.toLowerCase(), label, bytes, layers: ["VODKA 0.7.0"], link: false, outside: false, ...over });
  // What Free up space finds; `stuck` files can't be moved.
  const freeup = {
    extras: [extra("D:\\vodka\\dlss\\nvngx_dlss.dll", "NVIDIA DLSS", 50 * 2 ** 20), extra("D:\\vodka\\dlss\\nvngx_dlssd.dll", "NVIDIA DLSS", 60 * 2 ** 20),
      extra("D:\\vodka\\D3D12\\D3D12Core.dll", "Agility SDK", 6 * 2 ** 20, { link: true }), extra("D:\\tools\\sl.common.dll", "Streamline", 2 ** 20, { outside: true })],
    waiting: [{ id: "larp", name: "larp 1.3", files: 2, bytes: 100 * 2 ** 20 }], stuck: [] as string[],
  };
  const dlss5Files = new Set<string>();
  const libraries = fakeLibraries(files);

  return {
    state, prepared, preview, trash, freeup, results, files, mods, player, libraries,
    setBeforePlay(c: Check[]) { beforePlay = c; },
    handle(cmd: string, a: Record<string, unknown>): unknown {
      if (cmd.startsWith("libraries_")) return libraries.handle(cmd, a);
      switch (cmd) {
        case "get_state": return structuredClone(state);
        case "gpu_summary": return (window as unknown as { __gpu?: unknown }).__gpu ?? { name: "NVIDIA GeForce RTX 5070 Ti", vendor: "nvidia", vramGib: 16 };
        case "vram_last_run": return null;
        case "pc_check_list": return CHECKS;
        case "pc_checks": {
          if (a.beforePlay) return beforePlay;
          const ids = (a.ids as string[]).length ? (a.ids as string[]) : CHECKS.map((c) => c.id);
          return ids.map((i) => results[i]).filter(Boolean);
        }
        case "pc_fix": results[a.id as string] = { ...results[a.id as string], status: "ok", fix: null, detail: "Fixed." }; return "Applied.";
        case "install_files": return files;
        case "save_launcher_options": Object.assign(state.config, a); return null;
        case "save_install": {
          const i = { ...(a.install as AppView["config"]["installs"][0]) };
          if (!i.id) i.id = "new-install";
          state.config.installs = [...state.config.installs.filter((x) => x.id !== i.id), i];
          state.installs = state.config.installs.map((install) => ({ install, problems: [], warnings: [], sharesCacheWith: [], hasSchema: true, dlss5: "" }));
          return i;
        }
        case "update_player": Object.assign(player, a.player); state.players[0].player = { ...player }; return "";
        case "select_player": return null;
        case "fake_set": Object.assign(state, a); return null;
        case "set_sync": state.config.syncFolder = a.folder as string; state.config.machineName = a.machineName as string; return null;
        case "sync_share": player.syncId = `${player.id}-abc123`; state.players[0].player = { ...player }; return null;
        case "sync_remote_players": return player.syncId ? [{ syncId: player.syncId, name: player.name, createdBy: "PC", latest: null, lockedBy: "" }] : [];
        case "mods_view": return structuredClone(mods);
        case "mods_set_vise": mods.vise = a.on ? "on" : "off"; return null;
        case "mods_set_enabled": { const f = mods.installFiles.find((m) => m.name === a.name); if (f) f.enabled = a.on as boolean; return null; }
        case "mods_add": case "mods_add_reshade": return [];
        case "mods_remove": return "C:\\L\\_to_delete\\x";
        case "play": state.running = run("play"); return state.running;
        case "prepare_status": return prepared;
        case "prepare_start": {
          const step = (id: string) => ({ id, state: "waiting" as const, note: "" });
          state.job = { playerId: a.playerId as string, installId: a.installId as string, installName: "VODKA 0.7.0", choice: a.choice as string, steps: ["check", "seed", "translate:balanced", "preload"].map(step), stopping: false, ok: null };
          return state.job;
        }
        case "tool": state.running = run(String(a.tool).startsWith("translate") ? "translate" : String(a.tool).split(":")[0]); return state.running;
        case "reload_layer_types": return null;
        case "seen_layer_types": state.typeFiles = (state.typeFiles ?? []).map((f) => ({ ...f, state: f.state === "broken" ? "broken" : "ok" })); return null;
        case "layer_zip_inspect": return { exes: ["bin\\larp.exe"], files: 12, bytes: 5 << 20, folder: "D:\\deck\\imported-layers", name: "larp-1.4.0" };
        case "layer_zip_unpack":
          if (a.name === "taken") throw "D:\\deck\\imported-layers\\taken is there already.";
          return emitLater("unpack-progress", { done: 1, total: 2, folder: "bin\\larp.exe" }).then(() => `${a.folder}\\${a.name}`);
        case "find_installs": {
          if (String(a.folder ?? "").includes("imported-layers")) return [{ install: { ...state.config.installs[0], id: "", name: "Larp", exe: `${a.folder}\\bin\\larp.exe` }, found: [], check: [], gameDir: null, layout: "release", known: false }];
          if (a.wider !== undefined) state.config.findInstallsWider = a.wider as boolean;
          const wider = state.config.findInstallsWider;
          const found = (exe: string, name: string, known: boolean) => ({ install: { ...state.config.installs[0], id: "", name, exe }, found: [], check: [], gameDir: null, layout: "release", known });
          const list = [found("D:\\vodka\\vodka.exe", "VODKA 0.7.0", true), found("C:\\L\\larp-1.3\\larp.exe", "larp 1.3", false)];
          Object.assign(list[1], {
            vars: [{ name: "LARP_RT", value: "hardware", file: "larp-env.cmd", on: true }, { name: "LARP_RT", value: "off", file: "play.cmd", on: false }, { name: "LARP_ANISO_16", value: "1", file: "play.cmd", on: false }],
            unread: [{ file: "play.cmd", line: 7, text: "set /p LARP_RESOLUTION=<size.txt" }],
          });
          list[1].install.extraEnv = ["LARP_RT=hardware"];
          if (wider) list.push(found("C:\\vodka-old\\vodka.exe", "VODKA old", false));
          const folders = wider ? 3 : 2;
          // Progress arrives as events while the search runs.
          return (async () => {
            for (let i = 0; i <= folders; i++) await emitLater("find-progress", { done: i, total: folders, folder: i < folders ? `C:\\dir${i}` : "" });
            return list;
          })();
        }
        case "dlss5_view": {
          const files = [["nvngx_dlss.dll", true], ["nvngx_dlssd.dll", false], ["nvngx_dlssnr.dll", true], ["ReShade64.dll", true], ["renodx-dlss5.addon64", true]] as const;
          const fs = files.map(([n, req]) => ({ name: n, path: `D:\\vodka\\dlss5\\${n}`, present: dlss5Files.has(n), required: req, about: n }));
          const missing = fs.filter((f) => f.required && !f.present).map((f) => f.name);
          const on = player.options.reshade && player.options.reshade !== "off" ? "on" : "off";
          return { supported: true, installName: "VODKA 0.7.0", exeDir: "D:\\vodka", dlssDir: "D:\\vodka\\dlss", gpuTier: "RTX50", onForPlayer: on, installChoice: "",
            status: { folder: "D:\\vodka\\dlss5", exists: dlss5Files.size > 0, ready: missing.length === 0, files: fs, missing, model: dlss5Files.has("nvngx_dlssnr.dll") ? "RTX50" : "", modelLabel: "DLSS 5 model 310.9.16, NVIDIA's signed build (RTX 50)" } };
        }
        case "dlss5_add_files": for (const f of a.files as string[]) dlss5Files.add(f.split("\\").pop()!); return `${(a.files as string[]).length} files put in D:\\vodka\\dlss5.`;
        case "dlss5_copy_dlss": dlss5Files.add("nvngx_dlss.dll"); dlss5Files.add("nvngx_dlssd.dll"); return "Copied nvngx_dlss.dll, nvngx_dlssd.dll from D:\\vodka\\dlss.";
        case "dlss5_remove": dlss5Files.clear(); return "The DLSS 5 folder was moved to _to_delete.";
        case "archive_view": return { player: { ...player }, items: [], slots: [{ name: "slot0", version: 3, info: null }], backups: [["backup-1.zip", 1000, false]], chapters: [], unmatched: [], libraryDir: "C:\\L\\lib", backupsDir: "C:\\L\\bk", savesDir: "C:\\L\\saves" };
        case "start_preview": {
          const inst = state.config.installs[0];
          const own = (inst.extraEnv ?? []).filter((l) => l.includes("=")).map((l) => ({ name: l.split("=")[0], value: l.split("=")[1], from: "layer" }));
          const opt = player.options.resolution && !a.profileId ? [{ name: "LARP_RESOLUTION", value: player.options.resolution, from: "player" }] : [];
          return { layer: inst.name, player: a.profileId ? "" : player.name, profile: "Balanced", dir: "D:\\vodka", command: '"D:\\vodka\\vodka.exe" play -- -nolauncher', problems: preview.problems, without: ["LARP_", "VODKA_"],
            vars: [{ name: "LARP_GAME_DIR", value: "G:\\100% game", from: "type" }, ...own, ...opt, ...preview.vars] };
        }
        case "freeup_view": return structuredClone(freeup);
        case "freeup_move": {
          const go = freeup.extras.filter((x) => (a.paths as string[]).includes(x.path) && !freeup.stuck.includes(x.path));
          freeup.extras = freeup.extras.filter((x) => !go.includes(x));
          return { files: go.length, bytes: go.reduce((n, x) => n + x.bytes, 0), left: freeup.stuck.map((p) => `${p}: in use`) };
        }
        case "trash_view": return structuredClone(trash);
        case "trash_empty": { const b = trash.find((x) => x.id === a.id)!; b.items = b.items.filter((i) => !(a.names as string[]).includes(i.name)); return { bytes: b.bytes, left: [] }; }
        case "stop": return null;
        case "set_live_log": if (state.running) state.running.live = a.on as boolean; return null;
        case "error_db": return { entries: [] };
        case "open_path": return null;
        case "list_scripts": return { dir: "C:\\L\\scripts", scripts: [
          { file: "Check-Runtimes.cmd", about: "Shows which runtime files an install has. Downloads nothing.", usage: null, takesFolder: false },
          { file: "Get-DLSS5.cmd", about: "DLSS 5 (experimental): downloads DLSS 5's files.", usage: "Get-DLSS5.cmd [\"folder of vodka.exe\"]", takesFolder: true },
        ] };
        case "script_plan": {
          const inner = [`"C:\\L\\scripts\\${a.file}"`, ...(a.args as string[]).map((x) => `"${x}"`)].join(" ");
          return { file: a.file, script: `C:\\L\\scripts\\${a.file}`, program: "C:\\Windows\\system32\\cmd.exe", command: `"C:\\Windows\\system32\\cmd.exe" /c "${inner}"`, dir: "C:\\L\\scripts" };
        }
        case "run_script": return `${a.file} is running in its own window (process 99).`;
        case "get_schema": return { installId: "vodka-070", exeSha256: "", source: "", sections: ["", "picture"], keys: [{ key: "free_text", section: "", label: "free_text", description: "", values: [], valuesText: "", takesEffect: "", env: null, templateValue: "a,b,c" }, { key: "frame_rate", section: "picture", label: "Frame-rate cap", description: "Cap.", values: ["default", "30", "60"], valuesText: "", takesEffect: "At once.", env: "LARP_FPS_CAP", templateValue: "default" }, ...((window as unknown as { __keys?: [] }).__keys ?? [])] };
        case "save_profile": {
          const pr = a.profile as Profile;
          if (!pr.id) pr.id = pr.name.toLowerCase().replace(/[^a-z0-9]+/g, "-");
          state.profiles = [...state.profiles.filter((x) => x.id !== pr.id), pr];
          if (a.makeDefault || !state.config.defaultProfile) state.config.defaultProfile = pr.id;
          return pr;
        }
        case "profile_presets": return [
          { id: "dlss5", name: "DLSS 5", about: "DLSS 5 on.", values: { upscaler: "dlss", upscaler_mode: "quality" }, options: { dlss5: "on" } },
          { id: "steady30", name: "Steady 30", about: "30 fps.", values: { frame_rate: "30" }, options: { dlss5: "off" } },
        ];
        case "profile_from_preset": {
          const pr: Profile = { version: 1, id: String(a.presetId), name: String(a.name), values: { frame_rate: "30" }, options: { dlss5: a.presetId === "dlss5" ? "on" : "off" }, reshade: "", about: "From the preset" };
          state.profiles.push(pr);
          return pr;
        }
        case "find_settings_files": return [
          { path: "D:\\vodka-v0.6.0\\portable\\data\\7952987A\\settings.ini", folder: "D:\\vodka-v0.6.0\\portable\\data", modified: 1765000000, values: { frame_rate: "30", upscaler: "dlss" } },
          { path: "D:\\larp\\data\\7952987A\\settings.ini", folder: "D:\\larp\\data", modified: 1764000000, values: {} },
        ];
        case "import_profile": {
          const pr: Profile = { version: 1, id: `imp-${state.profiles.length}`, name: String(a.name), values: { frame_rate: "30" }, about: `Imported from ${a.path}` };
          state.profiles.push(pr);
          return pr;
        }
        case "reshade_create": case "reshade_from_dlss5": {
          const id = String(a.name).toLowerCase().replace(/[^a-z0-9]+/g, "-");
          const r: ReshadeProfile = { version: 1, id, name: String(a.name), about: "", dir: `C:\\L\\reshade-profiles\\${id}`, presets: ["ReShadePreset.ini"], preset: "ReShadePreset.ini", shaders: 0, textures: 0, strength: "1", style: "0", fastStart: true, addons: [{ name: "renodx-dlss5.addon64", on: true, managed: true }] };
          state.reshadeProfiles.push(r);
          return r;
        }
        case "reshade_duplicate": {
          const src = state.reshadeProfiles.find((x) => x.id === a.id)!;
          const id = String(a.name).toLowerCase().replace(/[^a-z0-9]+/g, "-");
          const r: ReshadeProfile = { ...src, id, name: String(a.name), dir: `C:\\L\\reshade-profiles\\${id}`, addons: src.addons.map((x) => ({ ...x })) };
          state.reshadeProfiles.push(r);
          return r;
        }
        case "reshade_add": { const r = state.reshadeProfiles.find((x) => x.id === a.id)!; if (a.what === "shaders") r.shaders += (a.files as string[]).length; if (a.what === "addons") for (const f of a.files as string[]) { const name = f.split("\\").pop()!; if (!r.addons.some((x) => x.name === name)) r.addons.push({ name, on: true, managed: false }); } return `${(a.files as string[]).length} files added`; }
        case "reshade_set_addon": { const r = state.reshadeProfiles.find((x) => x.id === a.id)!; r.addons = r.addons.map((x) => (x.name === a.name ? { ...x, on: a.on as boolean } : x)); return null; }
        case "reshade_set_fast_start": state.reshadeProfiles.find((x) => x.id === a.id)!.fastStart = a.on as boolean; return null;
        case "reshade_remove": state.reshadeProfiles = state.reshadeProfiles.filter((x) => x.id !== a.id); return null;
        case "reshade_folder": return `C:\\L\\reshade-profiles\\${a.id}${a.sub ? `\\${a.sub}` : ""}`;
        case "plugin:dialog|open": { const o = a.options as { multiple?: boolean; filters?: { extensions: string[] }[] } | undefined; return o?.multiple ? ["D:\\dl\\nvngx_dlssnr.dll", "D:\\dl\\ReShade64.dll", "D:\\dl\\renodx-dlss5.addon64"] : o?.filters?.[0]?.extensions.includes("ini") ? "D:\\picked\\settings.ini" : o?.filters?.[0]?.extensions.includes("zip") ? ((state as unknown as { zipPick?: string }).zipPick ?? "D:\\dl\\vice-deck-1.0.0-rc.2.zip") : null; }
        case "update_inspect": return { zip: String(a.zip), version: "1.0.0-rc.2", current: "1.0.0-rc.1", newer: true, exeSha256: "ab".repeat(32), verified: !String(a.zip).includes("bad"), files: ["README.md", "VERSION.txt", "vice-deck.exe"] };
        case "update_apply": return null;
        case "dxcache_view": {
          const gone = (state as unknown as { dxGone?: string[] }).dxGone ?? [];
          const groups = [
            { prefix: "408d", files: 30, bytes: 4.1 * 2 ** 30, newest: 1765735080, kinds: ["vodka"], installs: ["VODKA v0.7.0"] },
            { prefix: "0002", files: 11, bytes: 2.1 * 2 ** 30, newest: 1765735080, kinds: ["darner"], installs: ["Darner"] },
            { prefix: "23e0", files: 3, bytes: 72 * 1024, newest: 1765569360, kinds: [], installs: [] },
          ].filter((g) => !gone.includes(g.prefix));
          return { dir: "C:\\Users\\me\\AppData\\Local\\NVIDIA\\DXCache", exists: true, groups };
        }
        case "dxcache_clear": { const st = state as unknown as { dxGone?: string[] }; st.dxGone = [...(st.dxGone ?? []), ...(a.prefixes as string[])]; return "Moved 11 files"; }
        case "default_settings_ini": return { path: "D:\\vodka\\data\\7952987A\\settings.ini", exists: (state as unknown as { iniExists?: boolean }).iniExists ?? true };
        case "set_schema_source": return 12;
        case "layer_page": return {
          dataDir: "C:\\L\\layers\\vodka-070\\data", reference: (state as unknown as { reference?: boolean }).reference ? "C:\\L\\layers\\vodka-070\\data\\7952987A\\settings.ini" : null,
          otherInis: [{ path: "7952987A\\menu_style.ini", keys: [["style", "classic"]], about: { style: "Menu look." } }],
          envIni: "D:\\vodka\\env.ini", envIniValues: { LARP_RT: "off" },
          found: (state as unknown as { found?: unknown }).found ?? null, libraryMissing: 120, libraryPipelines: 6410,
        };
        case "discover_options": {
          const f = { vars: [{ name: "LARP_OWNED", values: "0, 1", default: "0", about: "Owned content.", source: "docs" }, { name: "LARP_SECRET_KNOB", values: "", default: "", about: "", source: "exe" }],
            flags: [{ flag: "--stream-budget", value: "<MB>", about: "Streaming budget", verb: "run" }], sources: ["D:\\vodka\\docs\\environment-variables.md"] };
          (state as unknown as { found?: unknown }).found = f;
          return f;
        }
        case "reference_set_aside": return null;
        case "save_global_env": state.config.globalEnv = a.lines as never; return null;
        case "pipeline_library": return { folder: "C:\\L\\pipeline-library", pipelines: 6410, bytes: 52_000_000, sources: [{ layer: "VODKA 0.7.0", time: "2026-12-18T10:00:00Z", added: 6410 }] };
        case "pipeline_seed": return 120;
        case "pipeline_collect_all": return 0;
        case "portable_plan": return { shared: [{ label: "NVIDIA DLSS", layers: ["vodka-070"], bytes: 100_000_000, ready: true }, { label: "AMD FSR", layers: ["vodka-070"], bytes: 0, ready: false }], layers: [{ id: "vodka-070", name: "VODKA 0.7.0", layerBytes: 40_000_000, smallBytes: 900_000_000, cacheBytes: 9_000_000_000 }], libraryBytes: 52_000_000, profilesBytes: 20_000, playersBytes: 300_000_000 };
        case "portable_make": return String((a.req as { dest: string }).dest);
        case "find_component_files": return [{ path: "D:\\other\\dlss\\nvngx_latewarp.dll", bytes: 2_000_000, known: true, layer: "VODKA 0.7.6" }];
        case "import_component_file": return "D:\\vodka\\dlss\\nvngx_latewarp.dll";
        case "replace_file_copies": return 1;
        case "perf_details": return {
          perf: { avgFps: 30, medianFps: 30, low1Fps: 20, frames: 9000, secs: 300, bound: "cpu", gpuBusy: 60, gpuShare: 0, cpuShare: 100, cappedShare: 0 },
          samples: Array.from({ length: 20 }, (_, i) => ({ t: 1_700_000_000 + i * 5, fps: 60 - i, ms: 1000 / (60 - i), draws: 1000 + i * 200, preparing: 0.4, beingMade: 10 })),
          bands: [{ drawsFrom: 1000, drawsTo: 1800, avgFps: 58, count: 4 }], fpsPer1000Draws: 5, correlation: -0.99, worst: [{ t: 1_700_000_095, fps: 41, ms: 24, draws: 4800, preparing: 0.4, beingMade: 10 }], avgPreparingMs: 0.4, mostBeingMade: 10 };
        case "perf_sessions": return [{ log: "C:\\L\\players\\zac\\logs\\run-20261218-1000.log", time: "20261218-1000", details: { perf: { avgFps: 30, medianFps: 30, low1Fps: 20, frames: 9000, secs: 300, bound: "cpu", gpuBusy: 60, gpuShare: 0, cpuShare: 100, cappedShare: 0 }, samples: [], bands: [], fpsPer1000Draws: null, correlation: null, worst: [], avgPreparingMs: null, mostBeingMade: null } }];
        default: return null;
      }
    },
  };
}
