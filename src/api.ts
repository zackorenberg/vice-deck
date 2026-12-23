import { invoke } from "@tauri-apps/api/core";

export type Install = {
  id: string; name: string; kind: string; exe: string; cacheDir: string; shaderReplace: string;
  dlssPath: string; streamlineDir: string; sdlPath: string; dlss5Dir?: string; console: string; extraEnv: string[];
  /** Launch option key → choice value; missing or "" = the layer's default. */
  options: Record<string, string>;
  /** The layer's own data folder ("" = layers\<id>\data beside config.json). */
  dataDir?: string;
  /** Runtime component → the folder its files are in ("" = automatic). */
  fileDirs?: Record<string, string>;
  /** Runtime component → a folder beside the exe its files are copied into before each run. */
  fileCopy?: Record<string, string>;
  args?: string[]; gameArgs?: string[];
  /** The Preload button's choice (a preloadModes id; "" = the recommended one). */
  preloadMode?: string;
  /** Other ini file (path in the data folder) → key → this layer's value. */
  iniValues?: Record<string, Record<string, string>>;
  /** Every-layer lines (their names) this layer doesn't take. */
  globalOff?: string[];
  ownLog?: string;
  /** Variables found in the layer → this layer's value. */
  foundEnv?: Record<string, string>;
  /** Library → "shared": taken from the libraries folder (src/libraries.ts). */
  libraries?: Record<string, string>;
};
export type GlobalVar = { line: string; on: boolean };
/** One step of a preparation, and the whole of it as the back end runs it. */
export type PrepareStep = { id: string; state: "waiting" | "running" | "done" | "warned" | "nothing" | "failed" | "stopped"; note: string };
export type PrepareJob = { playerId: string; installId: string; installName: string; choice: string; steps: PrepareStep[]; stopping: boolean; ok: boolean | null };
export type PrepareStatus = { state: "none" | "ready" | "stale" | "partly"; choice: string; date: string; changed: string[]; two: boolean; nothing?: boolean; noDrawn: boolean; filled?: boolean; notes: string[] };
export type PreloadMode = { id: string; label: string; about: string; steps: string[]; recommended?: boolean };
export type FoundVar = { name: string; values: string; default: string; about: string; source: "docs" | "exe" };
export type FoundFlag = { flag: string; value: string; about: string; verb: string };
export type Found = { vars: FoundVar[]; flags: FoundFlag[]; sources: string[] };
export type IniFile = { path: string; keys: [string, string][]; about: Record<string, string> };
export type LayerPage = { dataDir: string; reference: string | null; otherInis: IniFile[]; envIni: string | null; envIniValues: Record<string, string>; found: Found | null; libraryMissing: number; libraryPipelines: number };
export type LibrarySource = { layer: string; time: string; added: number };
export type Library = { folder: string; pipelines: number; bytes: number; sources: LibrarySource[] };
export type LayerSize = { id: string; name: string; layerBytes: number; smallBytes: number; cacheBytes: number };
export type PortablePlan = { layers: LayerSize[]; libraryBytes: number; profilesBytes: number; playersBytes: number; shared?: { label: string; layers: string[]; bytes: number; ready: boolean }[] };
export type PortableRequest = { dest: string; layers: { id: string; cache: "small" | "whole" | "none" }[]; library: boolean; profiles: boolean; players: boolean };
export type FoundFile = { path: string; bytes: number; known: boolean; layer: string };
export type Sample = { t: number; fps: number; ms: number; draws: number | null; preparing: number | null; beingMade: number | null };
export type Band = { drawsFrom: number; drawsTo: number; avgFps: number; count: number };
export type PerfDetails = { perf: Perf | null; samples: Sample[]; bands: Band[]; fpsPer1000Draws: number | null; correlation: number | null; worst: Sample[]; avgPreparingMs: number | null; mostBeingMade: number | null };
export type Session = { log: string; time: string; details: PerfDetails };
export type Detected = { install: Install; found: string[]; check: string[]; gameDir: string | null; layout: string; known: boolean; maybe?: string[];
  vars?: { name: string; value: string; file: string; on: boolean }[]; unread?: { file: string; line: number; text: string }[] };
/** A file in layer-types\\: state is new, changed, ok or broken. */
export type TypeFile = { file: string; id: string; label: string; changesBuiltIn: boolean; state: string; notes: string[]; commands: { what: string; line: string; admin: boolean }[] };
export type Config = {
  installs: Install[]; defaultInstall: string; gameDir: string; gameExeName: string; playersRoot: string;
  backupKeep: number; currentPlayer: string; defaultProfile: string; saveManagerDir: string; theme: string;
  syncFolder: string; machineName: string;
  showFps: boolean; minimizeWhilePlaying: boolean; checksBeforePlay: Record<string, boolean>; findInstallsWider: boolean;
  /** NAME=value lines passed to every layer. */
  globalEnv?: GlobalVar[];
};
export type OptionChoice = { value: string; label: string; env: string | null; gameArgs: string[]; envs?: Record<string, string>; envDefaults?: Record<string, string> };
/** custom: a value of one's own beside the choices; identity / retranslates: what changing it costs; since: the first layer version that reads it; group: "", "advanced" or "shaderFixes". */
export type LaunchOption = {
  key: string; label: string; about: string; env: string | null; choices: OptionChoice[];
  custom?: { kind: string; min: number | null; max: number | null; unit: string } | null; identity?: boolean; retranslates?: boolean; since?: string; group?: string;
  /** The choice the layer goes by when nothing is set. */
  default?: string;
};
export type ConsoleProfile = { id: string; label: string; since: string; console: string; settings: Record<string, string>; settingsNvidia: Record<string, string>; env: Record<string, string>; options?: Record<string, string>; minVramGiB: number; about: string };
export type QualityPreset = { id: string; label: string; about: string; settings: Record<string, string>; settingsNvidia: Record<string, string>; settingsOther: Record<string, string>;
  /** Launch options and the console it sets as well. */
  options?: Record<string, string>; console?: string };
export type Kind = {
  label: string; translate: string[] | null; prepareModes: Record<string, string[]>; launchOptions: LaunchOption[]; mods: { dirEnv: string | null; offEnv: string | null } | null;
  consoleProfiles?: ConsoleProfile[]; qualityPresets?: QualityPreset[];
  settingsList?: { how: string } | null; preloadModes?: PreloadMode[]; pipelineLibrary?: boolean; play?: string[];
};
/** version: the layer's version when it can be told; preload false: this exe has no preparation of its own; consoleFlag: its shader preparation takes --console (null = not checked yet). */
export type LayerCaps = { version: string | null; consoleFlag: boolean | null; preload?: boolean | null };
export type GpuSummary = { name: string; vendor: string; vramGib: number };
export type VramLastRun = { peakUsedMb: number; medianUsedMb: number; medianBudgetMb: number; pressure: boolean; gpu: string };
export type Status = "ok" | "warn" | "bad" | "info";
export type Check = { id: string; title: string; status: Status; detail: string; fix: string | null; admin: boolean; reboot: boolean };
export type CheckInfo = { id: string; title: string; about: string; admin: boolean };
export type FileResult = { component: string; label: string; purpose: string; folder: string; required: boolean; status: Status; detail: string; missing: string[]; different: string[]; script: string; chosen?: boolean; copyTo?: string; copyBlocked?: string[]; library?: string; sharedFrom?: string };
export type InstallFiles = { installName: string; files: FileResult[]; game: Check; shaders: Check | null; scriptsDir: string; dlss5Dir?: string | null };
export type ModFile = { name: string; enabled: boolean; bytes: number; kind: string; loadedByLayer: boolean };
export type ModsView = { supported: boolean; playerFolders: boolean; installName: string; installDir: string; installFiles: ModFile[]; playerDir: string; playerFiles: ModFile[]; mode: string; alsoLoaded: string[]; notes: string[]; vise: string };
export type Player = {
  id: string; name: string; color: string; profile: string; overrides: Record<string, string>; install: string;
  console: string; locked: boolean; created: string; lastPlayed: string; lastSummary: string;
  pinnedBackups: string[]; notes: Record<string, string>; pinnedSaves: string[]; syncId: string; copyToSaveManager: boolean;
  /** Keep larp's own save folder (%LOCALAPPDATA%\larp\data) in step with this player. */
  syncLarpFolder: boolean;
  /** Launch option key → choice value; "" = the install's. */
  options: Record<string, string>;
  /** "" the install's mods, "player" this player's own folder too, "off" none. */
  mods: string;
};
export type Dlss5File = { name: string; path: string; present: boolean; required: boolean; about: string };
export type Dlss5Status = { folder: string; exists: boolean; ready: boolean; files: Dlss5File[]; missing: string[]; model: string; modelLabel: string };
/** onForPlayer: the dlss5 launch option in effect for the player ("on", "off", or "" = off). */
export type Dlss5View = { supported: boolean; installName: string; exeDir: string; dlssDir: string; status: Dlss5Status; onForPlayer: string; installChoice: string; gpuTier: string; ownDir?: string | null };
export type PlayerCard = { player: Player; percent: number | null; mission: string | null; chapter: string | null; saves: number; dataDir: string; sync: SyncStatus | null };
export type SlotSum = { name: string; hash: string; title: string | null; percent: number | null; saved: string | null };
export type Side = { id: string; machine: string; thisPc: boolean; created: string; slots: SlotSum[]; furthest: number | null; suggested: boolean };
export type SyncStatus = { state: string; detail: string; lockMachine: string; lockSince: string; sides: Side[]; canPlay: boolean };
export type Manifest = { id: string; parents: string[]; machine: string; created: string; sessionStart: string; sessionEnd: string; kind: string; slots: SlotSum[]; furthest: number | null; summary: string };
export type HistoryItem = { manifest: Manifest; thisPc: boolean; isBase: boolean; tip: boolean };
export type RemoteView = { syncId: string; name: string; createdBy: string; latest: Manifest | null; lockedBy: string | null };
export type Prepared = { ready: boolean; status: SyncStatus; notes: string[] };
export type Profile = { version: number; id: string; name: string; values: Record<string, string>; options?: Record<string, string>; reshade?: string; about?: string; iniValues?: Record<string, Record<string, string>> };
export type Preset = { id: string; name: string; about: string; values: Record<string, string>; options: Record<string, string> };
export type FoundIni = { path: string; folder: string; modified: number; values: Record<string, string> };
export type ReshadeProfile = { version: number; id: string; name: string; about: string; dir: string; presets: string[]; preset: string; shaders: number; textures: number; strength: string; style: string; fastStart: boolean; addons: { name: string; on: boolean; managed: boolean }[] };
export type InstallView = { install: Install; problems: string[]; warnings: string[]; sharesCacheWith: string[]; hasSchema: boolean; dlss5: string; caps?: LayerCaps; reference?: boolean; consoleProfiles?: ConsoleProfile[];
  /** The launch options of the layer's own version, when they aren't the type's newest. */
  launchOptions?: LaunchOption[] | null };
export type RunInfo = { pid: number; mode: string; installId: string; installName: string; playerId: string; started: string; log: string; command: string; live: boolean };
export type AppView = {
  /** Edited data files of an older version, kept but no longer read. */
  setAside?: string[];
  typeFiles?: TypeFile[];
  version: string; root: string; exeDir: string; portable: boolean; config: Config; players: PlayerCard[]; profiles: Profile[]; reshadeProfiles: ReshadeProfile[];
  installs: InstallView[]; kinds: string[]; kindDefs: Record<string, Kind>; running: RunInfo | null; job?: PrepareJob | null; runningLayers: string[]; gameExeFound: boolean;
};
export type KeyInfo = { key: string; section: string; label: string; description: string; values: string[]; valuesText: string; takesEffect: string; env: string | null; templateValue: string };
export type Schema = { installId: string; exeSha256: string; source: string; sections: string[]; keys: KeyInfo[] };
export type Change = { key: string; before: string | null; after: string | null };
export type ErrorEntry = { id: string; codes: (number | string)[]; logPatterns: string[]; title: string; causes: string[]; steps: string[]; actions: string[]; source: string };
export type RunEnded = { mode: string; playerId: string; code: number | null; elapsedSecs: number; summary: string; backup: string | null; archived: number; settingsChanges: Change[]; errors: ErrorEntry[]; log: string; crash: string | null; shaderSummary: string | null; notes: string[]; perf?: Perf | null };
export type Perf = { avgFps: number; medianFps: number; low1Fps: number; frames: number; secs: number; bound: "gpu" | "cpu" | "capped" | "mixed" | "unknown"; gpuBusy: number | null; gpuShare: number; cpuShare: number; cappedShare: number };
export type Progress = { unit?: string; left: number | null; done: number | null; total: number | null; queued: number | null; complete: boolean; elapsedSecs: number; rate: number | null; etaSecs: number | null; fps: number | null; frameMs: number | null };
export type SaveInfo = { slot: string; title: string | null; mission: string | null; autosave: boolean | null; percent: number | null; saved: string; archived: string; hash: string; display?: string; install?: string };
export type ArchiveItem = { entry: { id: string; dir: string; info: SaveInfo }; group: string; order: number; matched: boolean; autosave: boolean; inSlot: string | null; note: string; pinned: boolean };
export type Slot = { name: string; slot: number; containerDir: string; version: number; info: { title: string; percent: number | null; saved: string | null } | null; hash: string };
export type ArchiveView = { player: Player; items: ArchiveItem[]; slots: Slot[]; backups: [string, number, boolean][]; chapters: string[]; unmatched: string[]; libraryDir: string; backupsDir: string; savesDir: string };

export type Script = { file: string; about: string; usage: string | null; takesFolder: boolean };
export type ScriptPlan = { file: string; script: string; program: string; command: string; dir: string };

/** Which checks have been run on this PC (for Getting started): "pc" and "layer". */
export const checked = (what: "pc" | "layer") => localStorage.getItem(`vd.checked.${what}`) === "1";
function markChecked(what: "pc" | "layer") { localStorage.setItem(`vd.checked.${what}`, "1"); }

export const api = {
  listScripts: () => invoke<{ dir: string; scripts: Script[] }>("list_scripts"),
  scriptPlan: (file: string, args: string[]) => invoke<ScriptPlan>("script_plan", { file, args }),
  runScript: (file: string, args: string[]) => invoke<string>("run_script", { file, args }),
  state: () => invoke<AppView>("get_state"),
  savePaths: (a: { gameDir: string; gameExeName: string; playersRoot: string; backupKeep: number; saveManagerDir: string; theme: string }) => invoke<void>("save_paths", a),
  saveInstall: (install: Install, makeDefault: boolean) => invoke<Install>("save_install", { install, makeDefault }),
  removeInstall: (id: string) => invoke<void>("remove_install", { id }),
  setDefaultInstall: (id: string) => invoke<void>("set_default_install", { id }),
  reloadLayerTypes: () => invoke<void>("reload_layer_types"),
  seenLayerTypes: () => invoke<void>("seen_layer_types"),
  layerZipInspect: (zip: string) => invoke<{ exes: string[]; files: number; bytes: number; folder: string; name: string }>("layer_zip_inspect", { zip }),
  layerZipUnpack: (zip: string, folder: string, name: string) => invoke<string>("layer_zip_unpack", { zip, folder, name }),
  findInstalls: (folder?: string, wider?: boolean) => invoke<Detected[]>("find_installs", { folder, wider }),
  createPlayer: (name: string) => invoke<Player>("create_player", { name }),
  updatePlayer: (player: Player) => invoke<string>("update_player", { player }),
  selectPlayer: (id: string) => invoke<void>("select_player", { id }),
  deletePlayer: (id: string, confirmName: string) => invoke<string>("delete_player", { id, confirmName }),
  saveProfile: (profile: Profile, makeDefault: boolean) => invoke<Profile>("save_profile", { profile, makeDefault }),
  deleteProfile: (id: string) => invoke<void>("delete_profile", { id }),
  importProfile: (name: string, path: string) => invoke<Profile>("import_profile", { name, path }),
  profilePresets: () => invoke<Preset[]>("profile_presets"),
  profileFromPreset: (presetId: string, name: string) => invoke<Profile>("profile_from_preset", { presetId, name }),
  findSettingsFiles: (extra?: string) => invoke<FoundIni[]>("find_settings_files", { extra }),
  reshadeCreate: (name: string, from?: string) => invoke<ReshadeProfile>("reshade_create", { name, from }),
  reshadeFromDlss5: (playerId: string, name: string) => invoke<ReshadeProfile>("reshade_from_dlss5", { playerId, name }),
  reshadeRename: (id: string, name: string) => invoke<void>("reshade_rename", { id, name }),
  reshadeRemove: (id: string) => invoke<void>("reshade_remove", { id }),
  reshadeAdd: (id: string, what: string, files: string[]) => invoke<string>("reshade_add", { id, what, files }),
  reshadeDuplicate: (id: string, name: string) => invoke<ReshadeProfile>("reshade_duplicate", { id, name }),
  reshadeSetAddon: (id: string, name: string, on: boolean) => invoke<void>("reshade_set_addon", { id, name, on }),
  reshadeSetFastStart: (id: string, on: boolean) => invoke<void>("reshade_set_fast_start", { id, on }),
  reshadeSetPreset: (id: string, file: string) => invoke<void>("reshade_set_preset", { id, file }),
  reshadeExport: (id: string, to: string) => invoke<void>("reshade_export", { id, to }),
  reshadeFolder: (id: string, sub: string) => invoke<string>("reshade_folder", { id, sub }),
  schema: (installId: string) => invoke<Schema | null>("get_schema", { installId }),
  updateInspect: (zip: string) => invoke<UpdateInfo>("update_inspect", { zip }),
  updateApply: (zip: string) => invoke<void>("update_apply", { zip }),
  dxcacheView: () => invoke<DxCacheView>("dxcache_view"),
  dxcacheClear: (prefixes: string[]) => invoke<string>("dxcache_clear", { prefixes }),
  defaultSettingsIni: (installId: string) => invoke<{ path: string; exists: boolean } | null>("default_settings_ini", { installId }),
  setSchemaSource: (installId: string, path: string) => invoke<number>("set_schema_source", { installId, path }),
  resolveSetting: (playerId: string, key: string, value: string | null, action: "keep" | "profile" | "discard") => invoke<void>("resolve_setting", { playerId, key, value, action }),
  setLiveLog: (on: boolean) => invoke<void>("set_live_log", { on }),
  play: (playerId?: string, installId?: string) => invoke<RunInfo>("play", { playerId, installId }),
  prepareStatus: (playerId: string, installId: string) => invoke<PrepareStatus>("prepare_status", { playerId, installId }),
  prepareStart: (playerId: string, installId: string, choice: string) => invoke<PrepareJob>("prepare_start", { playerId, installId, choice }),
  tool: (tool: string, playerId?: string, installId?: string) => invoke<RunInfo>("tool", { tool, playerId, installId }),
  stop: (force: boolean) => invoke<void>("stop", { force }),
  errorDb: () => invoke<{ entries: ErrorEntry[] }>("error_db"),
  backupNow: (playerId: string) => invoke<string>("backup_now", { playerId }),
  archive: (playerId: string) => invoke<ArchiveView>("archive_view", { playerId }),
  assignChapter: (mission: string, chapter: string) => invoke<void>("assign_chapter", { mission, chapter }),
  setSaveNote: (playerId: string, entryId: string, note?: string, pinned?: boolean) => invoke<void>("set_save_note", { playerId, entryId, note, pinned }),
  pinBackup: (playerId: string, name: string, pinned: boolean) => invoke<void>("pin_backup", { playerId, name, pinned }),
  restoreSave: (playerId: string, entryId: string, toSlot: number | null, confirmName?: string) => invoke<string>("restore_save", { playerId, entryId, toSlot, confirmName }),
  restoreBackup: (playerId: string, name: string, confirmName?: string) => invoke<string>("restore_backup", { playerId, name, confirmName }),
  copySave: (fromPlayer: string, entryId: string, toPlayer: string) => invoke<void>("copy_save_to_player", { fromPlayer, entryId, toPlayer }),
  importSaves: (playerId: string, source: string) => invoke<string>("import_saves", { playerId, source }),
  importLibrary: (playerId: string, source: string) => invoke<string>("import_library", { playerId, source }),
  defaultSavesFolder: () => invoke<string>("default_saves_folder"),
  open: (path: string) => invoke<void>("open_path", { path }),
  setSync: (folder: string, machineName: string) => invoke<void>("set_sync", { folder, machineName }),
  syncPrepare: (playerId: string) => invoke<Prepared>("sync_prepare", { playerId }),
  syncNow: (playerId: string) => invoke<string>("sync_now", { playerId }),
  syncResolve: (playerId: string, keepId: string) => invoke<string>("sync_resolve", { playerId, keepId }),
  syncForceUnlock: (playerId: string, confirmName: string) => invoke<string>("sync_force_unlock", { playerId, confirmName }),
  modsSetVise: (playerId: string, on: boolean) => invoke<void>("mods_set_vise", { playerId, on }),
  syncShare: (playerId: string) => invoke<void>("sync_share", { playerId }),
  syncRemote: () => invoke<RemoteView[]>("sync_remote_players"),
  syncJoin: (syncId: string, playerId?: string) => invoke<string>("sync_join", { syncId, playerId }),
  syncStop: (playerId: string) => invoke<void>("sync_stop", { playerId }),
  syncHistory: (playerId: string) => invoke<HistoryItem[]>("sync_history", { playerId }),
  saveLauncherOptions: (a: { showFps: boolean; minimizeWhilePlaying: boolean; checksBeforePlay: Record<string, boolean> }) => invoke<void>("save_launcher_options", a),
  checkList: () => invoke<CheckInfo[]>("pc_check_list"),
  checks: (ids: string[], installId?: string, beforePlay?: boolean) => invoke<Check[]>("pc_checks", { ids, installId, beforePlay }).then((r) => { if (!beforePlay && r.length) markChecked("pc"); return r; }),
  fix: (id: string, installId?: string) => invoke<string>("pc_fix", { id, installId }),
  installFiles: (installId?: string) => invoke<InstallFiles>("install_files", { installId }).then((r) => { markChecked("layer"); return r; }),
  mods: (playerId: string, installId?: string) => invoke<ModsView>("mods_view", { playerId, installId }),
  modSetEnabled: (scope: string, playerId: string, name: string, on: boolean) => invoke<void>("mods_set_enabled", { scope, playerId, name, on }),
  modsAdd: (scope: string, playerId: string, files: string[]) => invoke<string[]>("mods_add", { scope, playerId, files }),
  modRemove: (scope: string, playerId: string, name: string) => invoke<string>("mods_remove", { scope, playerId, name }),
  dlss5: (playerId: string) => invoke<Dlss5View>("dlss5_view", { playerId }),
  dlss5AddFiles: (playerId: string, files: string[]) => invoke<string>("dlss5_add_files", { playerId, files }),
  dlss5CopyDlss: (playerId: string) => invoke<string>("dlss5_copy_dlss", { playerId }),
  dlss5Remove: (playerId: string) => invoke<string>("dlss5_remove", { playerId }),
  gpuSummary: () => invoke<GpuSummary | null>("gpu_summary"),
  vramLastRun: (playerId: string) => invoke<VramLastRun | null>("vram_last_run", { playerId }),
  saveGlobalEnv: (lines: GlobalVar[]) => invoke<void>("save_global_env", { lines }),
  layerPage: (installId: string) => invoke<LayerPage>("layer_page", { installId }),
  discoverOptions: (installId: string, again: boolean) => invoke<Found>("discover_options", { installId, again }),
  referenceSetAside: (installId: string) => invoke<void>("reference_set_aside", { installId }),
  pipelineLibrary: () => invoke<Library>("pipeline_library"),
  pipelineSeed: (installId: string) => invoke<number>("pipeline_seed", { installId }),
  pipelineCollectAll: () => invoke<number>("pipeline_collect_all"),
  portablePlan: () => invoke<PortablePlan>("portable_plan"),
  portableMake: (req: PortableRequest) => invoke<string>("portable_make", { req }),
  findComponentFiles: (component: string) => invoke<FoundFile[]>("find_component_files", { component }),
  importComponentFile: (installId: string, component: string, path: string) => invoke<string>("import_component_file", { installId, component, path }),
  replaceFileCopies: (installId: string, component: string) => invoke<number>("replace_file_copies", { installId, component }),
  perfDetails: (log: string) => invoke<PerfDetails | null>("perf_details", { log }),
  perfSessions: (playerId: string) => invoke<Session[]>("perf_sessions", { playerId }),
  modsAddReshade: (scope: string, playerId: string, dll: string, addons: string[]) => invoke<string[]>("mods_add_reshade", { scope, playerId, dll, addons }),
};

export type UpdateInfo = { zip: string; version: string; current: string; newer: boolean; exeSha256: string; verified: boolean; files: string[] };

export type DxCacheGroup = { prefix: string; files: number; bytes: number; newest: number; kinds: string[]; installs: string[] };
export type DxCacheView = { dir: string; exists: boolean; groups: DxCacheGroup[] };
