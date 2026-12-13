// A fake back end: the answers the UI tests need, kept in memory.
import type { AppView, Check, CheckInfo, InstallFiles, Kind, ModsView, Player, RunInfo } from "../../src/api";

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
  ],
  mods: { dirEnv: "LARP_MODS_DIR", offEnv: "LARP_NO_MODS" },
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
    lastSummary: "", pinnedBackups: [], notes: {}, pinnedSaves: [], syncId: "", copyToSaveManager: false, options: {}, mods: "", dlss5: "",
  };
  const state: AppView = {
    version: "0.9.0", root: "C:\\L", exeDir: "C:\\L", portable: true,
    config: {
      installs: [{ id: "vodka-070", name: "VODKA 0.7.0", kind: "vodka", exe: "D:\\vodka\\vodka.exe", cacheDir: "D:\\cache", shaderReplace: "", dlssPath: "", streamlineDir: "", sdlPath: "", console: "", extraEnv: [], options: { resolution: "2560x1440" } }],
      defaultInstall: "vodka-070", gameDir: "D:\\game", gameExeName: "game_scarlett_master.exe", playersRoot: "players", backupKeep: 10, currentPlayer: "zac",
      defaultProfile: "", saveManagerDir: "", theme: "dark", syncFolder: "", machineName: "PC", showFps: true, minimizeWhilePlaying: false, checksBeforePlay: {}, findInstallsWider: false,
    },
    players: [{ player, percent: 35.6, mission: "Afternoon Delight", chapter: "Chapter 2", saves: 2, dataDir: "C:\\L\\players\\zac\\data", sync: null }],
    profiles: [], installs: [], kinds: ["vodka"], kindDefs: { vodka }, running: null, runningLayers: [], gameExeFound: true,
  };
  state.installs = state.config.installs.map((install) => ({ install, problems: [], warnings: ["Cache folder is inside D:\\vodka (holds .larp-root). Fine for a release or portable layer; a source build would refuse it."], sharesCacheWith: [], hasSchema: true }));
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
    playerFiles: [],
  };
  const run = (mode: string): RunInfo => ({ pid: 4242, mode, installId: "vodka-070", installName: "VODKA 0.7.0", playerId: "zac", started: "", log: "C:\\L\\run.log", command: "vodka.exe run" });
  let beforePlay: Check[] = [];
  let dlss5: { folder: string; reshade: string; addon: string; model: string; enabled: boolean; missing: string[] } | null = null;
  const picks = ["D:\\dl\\ReShade64.dll", "D:\\dl\\renodx-dlss5.addon64", "D:\\dl\\nvngx_dlssnr.dll"];
  let pick = 0;

  return {
    state, results, files, mods, player,
    setBeforePlay(c: Check[]) { beforePlay = c; },
    handle(cmd: string, a: Record<string, unknown>): unknown {
      switch (cmd) {
        case "get_state": return structuredClone(state);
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
          state.installs = state.config.installs.map((install) => ({ install, problems: [], warnings: [], sharesCacheWith: [], hasSchema: true }));
          return i;
        }
        case "update_player": Object.assign(player, a.player); state.players[0].player = { ...player }; return "";
        case "select_player": return null;
        case "mods_view": return structuredClone(mods);
        case "mods_set_enabled": { const f = mods.installFiles.find((m) => m.name === a.name); if (f) f.enabled = a.on as boolean; return null; }
        case "mods_add": case "mods_add_reshade": return [];
        case "mods_remove": return "C:\\L\\_to_delete\\x";
        case "play": state.running = run("play"); return state.running;
        case "tool": state.running = run(String(a.tool).startsWith("translate") ? "translate" : String(a.tool)); return state.running;
        case "find_installs": {
          if (a.wider !== undefined) state.config.findInstallsWider = a.wider as boolean;
          const wider = state.config.findInstallsWider;
          const found = (exe: string, name: string, known: boolean) => ({ install: { ...state.config.installs[0], id: "", name, exe }, found: [], check: [], gameDir: null, layout: "release", known });
          const list = [found("D:\\vodka\\vodka.exe", "VODKA 0.7.0", true), found("C:\\L\\larp-1.3\\larp.exe", "larp 1.3", false)];
          if (wider) list.push(found("C:\\vodka-old\\vodka.exe", "VODKA old", false));
          const folders = wider ? 3 : 2;
          // Progress arrives as events while the search runs.
          return (async () => {
            for (let i = 0; i <= folders; i++) await emitLater("find-progress", { done: i, total: folders, folder: i < folders ? `C:\\dir${i}` : "" });
            return list;
          })();
        }
        case "dlss5_view": return { supported: true, playerFolders: true, installName: "VODKA 0.7.0", installDir: "D:\\vodka\\mods", playerDir: "C:\\L\\players\\zac\\mods", exeDir: "D:\\vodka", install: dlss5 ? structuredClone(dlss5) : null, player: null, choice: player.dlss5 };
        case "dlss5_setup": dlss5 = { folder: "D:\\vodka\\mods", reshade: "ReShade64.dll", addon: "renodx-dlss5.addon64", model: "D:\\vodka\\nvngx_dlssnr.dll", enabled: true, missing: [] }; return "DLSS 5 set up in D:\\vodka\\mods.";
        case "dlss5_set": if (dlss5) dlss5.enabled = a.on as boolean; return null;
        case "dlss5_remove": dlss5 = null; return "DLSS 5 removed: 3 files moved to _to_delete.";
        case "stop": return null;
        case "error_db": return { entries: [] };
        case "open_path": return null;
        case "plugin:dialog|open": return picks[pick++ % 3];
        default: return null;
      }
    },
  };
}
