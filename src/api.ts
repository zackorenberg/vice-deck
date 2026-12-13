import { invoke } from "@tauri-apps/api/core";

export type Install = {
  id: string; name: string; kind: string; exe: string; cacheDir: string; shaderReplace: string;
  dlssPath: string; streamlineDir: string; sdlPath: string; console: string; extraEnv: string[];
};
export type Detected = { install: Install; found: string[]; check: string[]; gameDir: string | null; layout: string };
export type Config = {
  installs: Install[]; defaultInstall: string; gameDir: string; gameExeName: string; playersRoot: string;
  backupKeep: number; currentPlayer: string; defaultProfile: string; saveManagerDir: string; theme: string;
  syncFolder: string; machineName: string;
};
export type Player = {
  id: string; name: string; color: string; profile: string; overrides: Record<string, string>; install: string;
  console: string; locked: boolean; created: string; lastPlayed: string; lastSummary: string;
  pinnedBackups: string[]; notes: Record<string, string>; pinnedSaves: string[]; syncId: string; copyToSaveManager: boolean;
};
export type PlayerCard = { player: Player; percent: number | null; mission: string | null; chapter: string | null; saves: number; dataDir: string; sync: SyncStatus | null };
export type SlotSum = { name: string; hash: string; title: string | null; percent: number | null; saved: string | null };
export type Side = { id: string; machine: string; thisPc: boolean; created: string; slots: SlotSum[]; furthest: number | null; suggested: boolean };
export type SyncStatus = { state: string; detail: string; lockMachine: string; lockSince: string; sides: Side[]; canPlay: boolean };
export type Manifest = { id: string; parents: string[]; machine: string; created: string; sessionStart: string; sessionEnd: string; kind: string; slots: SlotSum[]; furthest: number | null; summary: string };
export type HistoryItem = { manifest: Manifest; thisPc: boolean; isBase: boolean; tip: boolean };
export type RemoteView = { syncId: string; name: string; createdBy: string; latest: Manifest | null; lockedBy: string | null };
export type Prepared = { ready: boolean; status: SyncStatus; notes: string[] };
export type Profile = { version: number; id: string; name: string; values: Record<string, string> };
export type InstallView = { install: Install; problems: string[]; sharesCacheWith: string[]; hasSchema: boolean };
export type RunInfo = { pid: number; mode: string; installId: string; installName: string; playerId: string; started: string; log: string; command: string };
export type AppView = {
  root: string; exeDir: string; portable: boolean; config: Config; players: PlayerCard[]; profiles: Profile[];
  installs: InstallView[]; kinds: string[]; running: RunInfo | null; runningLayers: string[]; gameExeFound: boolean;
};
export type KeyInfo = { key: string; section: string; label: string; description: string; values: string[]; valuesText: string; takesEffect: string; env: string | null; templateValue: string };
export type Schema = { installId: string; exeSha256: string; source: string; sections: string[]; keys: KeyInfo[] };
export type Change = { key: string; before: string | null; after: string | null };
export type ErrorEntry = { id: string; codes: (number | string)[]; logPatterns: string[]; title: string; causes: string[]; steps: string[]; actions: string[]; source: string };
export type RunEnded = { mode: string; playerId: string; code: number | null; elapsedSecs: number; summary: string; backup: string | null; archived: number; settingsChanges: Change[]; errors: ErrorEntry[]; log: string };
export type Progress = { left: number | null; done: number | null; total: number | null; queued: number | null; complete: boolean; elapsedSecs: number; rate: number | null; etaSecs: number | null };
export type SaveInfo = { slot: string; title: string | null; mission: string | null; autosave: boolean | null; percent: number | null; saved: string; archived: string; hash: string; display?: string; install?: string };
export type ArchiveItem = { entry: { id: string; dir: string; info: SaveInfo }; group: string; order: number; matched: boolean; autosave: boolean; inSlot: string | null; note: string; pinned: boolean };
export type Slot = { name: string; slot: number; containerDir: string; version: number; info: { title: string; percent: number | null; saved: string | null } | null; hash: string };
export type ArchiveView = { player: Player; items: ArchiveItem[]; slots: Slot[]; backups: [string, number, boolean][]; chapters: string[]; unmatched: string[]; libraryDir: string; backupsDir: string; savesDir: string };

export const api = {
  state: () => invoke<AppView>("get_state"),
  savePaths: (a: { gameDir: string; gameExeName: string; playersRoot: string; backupKeep: number; saveManagerDir: string; theme: string }) => invoke<void>("save_paths", a),
  saveInstall: (install: Install, makeDefault: boolean) => invoke<Install>("save_install", { install, makeDefault }),
  removeInstall: (id: string) => invoke<void>("remove_install", { id }),
  setDefaultInstall: (id: string) => invoke<void>("set_default_install", { id }),
  findInstalls: (folder?: string) => invoke<Detected[]>("find_installs", { folder }),
  createPlayer: (name: string) => invoke<Player>("create_player", { name }),
  updatePlayer: (player: Player) => invoke<string>("update_player", { player }),
  selectPlayer: (id: string) => invoke<void>("select_player", { id }),
  deletePlayer: (id: string, confirmName: string) => invoke<string>("delete_player", { id, confirmName }),
  saveProfile: (profile: Profile, makeDefault: boolean) => invoke<Profile>("save_profile", { profile, makeDefault }),
  deleteProfile: (id: string) => invoke<void>("delete_profile", { id }),
  importProfile: (name: string, path: string) => invoke<Profile>("import_profile", { name, path }),
  schema: (installId: string) => invoke<Schema | null>("get_schema", { installId }),
  setSchemaSource: (installId: string, path: string) => invoke<number>("set_schema_source", { installId, path }),
  resolveSetting: (playerId: string, key: string, value: string | null, action: "keep" | "profile" | "discard") => invoke<void>("resolve_setting", { playerId, key, value, action }),
  play: (playerId?: string, installId?: string) => invoke<RunInfo>("play", { playerId, installId }),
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
  logTail: (path: string, lines: number) => invoke<string>("read_log_tail", { path, lines }),
  setSync: (folder: string, machineName: string) => invoke<void>("set_sync", { folder, machineName }),
  syncStatus: (playerId: string) => invoke<SyncStatus>("sync_status", { playerId }),
  syncPrepare: (playerId: string) => invoke<Prepared>("sync_prepare", { playerId }),
  syncNow: (playerId: string) => invoke<string>("sync_now", { playerId }),
  syncResolve: (playerId: string, keepId: string) => invoke<string>("sync_resolve", { playerId, keepId }),
  syncForceUnlock: (playerId: string, confirmName: string) => invoke<string>("sync_force_unlock", { playerId, confirmName }),
  syncShare: (playerId: string) => invoke<void>("sync_share", { playerId }),
  syncRemote: () => invoke<RemoteView[]>("sync_remote_players"),
  syncJoin: (syncId: string, playerId?: string) => invoke<string>("sync_join", { syncId, playerId }),
  syncStop: (playerId: string) => invoke<void>("sync_stop", { playerId }),
  syncHistory: (playerId: string) => invoke<HistoryItem[]>("sync_history", { playerId }),
};
