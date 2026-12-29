import { Channel, isTauri, invoke as tauriInvoke } from "@tauri-apps/api/core";

import type { KeymapData } from "./keymap";

export const demoMode = import.meta.env.VITE_DEMO === "1" || !isTauri();
const invoke: typeof tauriInvoke = demoMode
  ? async (command, args) => (await import("./demo")).demoInvoke(command, args)
  : tauriInvoke;

export type Account = { xuid: string; gamertag: string | null };
export type Profile = { gamertag: string | null; gamerscore: number | null; gamerpic: string | null };

export type CaptureKind = "clip" | "screenshot";
export type Capture = {
  id: string;
  contentId: string;
  kind: CaptureKind;
  titleId: string | null;
  titleName: string;
  date: string | null;
  uploadedAt?: string | null;
  durationSeconds: number | null;
  width: number | null;
  height: number | null;
  thumbnail: string | null;
  media: string | null;
  mediaExpiry: string | null;
  /** Upload state when not the normal "Published", e.g. "PendingUpload". */
  state: string | null;
  restricted: boolean;
  views: number | null;
  likes: number | null;
  device: string | null;
};
export type PageCursor = { continuation: string | null; skip: number };
export type BackupPreferences = {
  since: number | null;
  kind: CaptureKind | null;
  minutes: number;
  parallel: number;
  folders: "flat" | "game" | "month" | "gameMonth";
  dateFirst: boolean;
  notify: boolean;
  /** Save a capture again when its file was deleted or moved. */
  restoreDeleted: boolean;
};
export type DownloadJob = {
  item: Capture;
  /** Queued by capture backup rather than by the user. */
  automatic: boolean;
  status: "queued" | "running" | "failed" | "canceled" | "saved";
  bytes: number;
  total: number | null;
  /** Average bytes per second. */
  rate: number;
  error: string | null;
};
export type BackupStatus = {
  /** The account's download history is loaded. */
  ready: boolean;
  /** The history can't be read: downloads work, backups don't. */
  manualOnly: boolean;
  preferences: BackupPreferences;
  checking: boolean;
  /** Looking through older pages for "Download selected". */
  collecting: boolean;
  /** Downloads wait for the connection to come back. */
  offline: boolean;
  lastCheck: number | null;
  /** Why the last check failed. */
  problem: string | null;
};
/** A saved file and what is in it, no matter whether Xbox still has the capture. */
export type SavedCapture = { path: string; item: Capture };
/** Updates from the download service, which runs with or without a window. */
export type DownloadEvent =
  | { type: "snapshot"; jobs: DownloadJob[]; files: Record<string, SavedCapture>; status: BackupStatus }
  | { type: "jobs"; jobs: DownloadJob[] }
  | { type: "progress"; id: string; bytes: number; total: number | null; rate: number }
  | { type: "removed"; ids: string[] }
  | { type: "files"; files: Record<string, SavedCapture | null> }
  | { type: "status"; status: BackupStatus }
  | { type: "notice"; kind: "saved" | "failed" | "signInRequired"; text: string };
export type CaptureSelection = {
  kind: CaptureKind | null;
  game: string | null;
  titleId?: string;
  excluded: string[];
};
export type CaptureChunk = { items: Capture[]; next: PageCursor | null };
export type DeleteOutcome = { deleted: string[]; failed: Array<{ id: string; message: string }> };

export type RemoteAction =
  | "power.wakeUp"
  | "power.turnOff"
  | "power.reboot"
  | "audio.mute"
  | "audio.unmute"
  | "audio.volumeUp"
  | "audio.volumeDown"
  | "media.play"
  | "media.pause"
  | "media.next"
  | "media.previous"
  | "shell.home"
  | "shell.back"
  | `key.${RemoteKey}`;
export type RemoteKey = "A" | "B" | "X" | "Y" | "Up" | "Down" | "Left" | "Right" | "View" | "Menu" | "Nexus";
export type CommandSent = { opId: string | null };
export type OperationStatus = { state: "pending" | "succeeded" | "failed"; message: string | null };
export type InstalledApp = {
  productId: string | null;
  titleId: string | null;
  name: string;
  isGame: boolean;
  sizeBytes: number | null;
  lastActive: string | null;
  /** Needed to uninstall; null when the console didn't report one. */
  instanceId: string | null;
};
export type InstallEvent = {
  eventType: string;
  eventTime: string | null;
  productId: string | null;
  instanceId: string | null;
  titleId: string | null;
  name: string;
  totalBytes: number | null;
  streamedBytes: number | null;
  readyToPlayBytes: number | null;
  transferState: string | null;
  progress: number | null;
};

export type Completion = "completed" | "inProgress" | "notStarted" | "none";
export type StoreKind = "game" | "dlc" | "consumable";
export type StorePrice = {
  currencyCode: string;
  listPrice: number;
  msrp?: number | null;
};
export type Game = {
  titleId: string;
  name: string;
  isGame: boolean;
  cover: string | null;
  square: string | null;
  hero: string | null;
  logo: string | null;
  platforms: string[];
  isGamePass: boolean | null;
  lastPlayed: string | null;
  achievements: { current: number; total: number; currentGamerscore: number; totalGamerscore: number };
  hasAchievements: boolean;
  progress: number;
  completion: Completion;
  /** Store product id when known (Game Pass catalog / installed list); used to install. */
  productId?: string | null;
  /** List price in the configured store market (Store search / catalog hydrate). */
  storePrice?: StorePrice | null;
  /** Store item category: game, dlc, or consumable (Store search / catalog hydrate). */
  storeKind?: StoreKind | null;
  consoleInstallBytes?: number;
  consoleDownloadBytes?: number;
};
/** Lowercase product ids with the day a game arrived or leaves, in milliseconds since 1970. */
export type GamePassNews = Record<"added" | "leaving", Record<string, number | null>>;
export type TitleDetail = {
  description: string | null;
  shortDescription: string | null;
  developerName: string | null;
  publisherName: string | null;
  releaseDate: string | null;
  genres: string[];
  /** Store product id, used to install the game on a console. */
  productId: string | null;
};
export type Achievement = {
  id: string;
  name: string;
  description: string | null;
  lockedDescription: string | null;
  unlocked: boolean;
  isSecret: boolean;
  gamerscore: number;
  unlockDate: string | null;
  icon: string | null;
  rarity: { category: string | null; percentage: number | null } | null;
  progressCurrent: string | null;
  progressTarget: string | null;
};

export type Console = {
  id: string;
  name: string;
  model: string;
  powerState: string | null;
  streamingEnabled: boolean;
  remoteManagementEnabled: boolean;
  storage: Array<{ name: string; isDefault: boolean; freeBytes: number | null; totalBytes: number | null }>;
};

export type Settings = {
  version: string;
  downloadDirectory: string;
  customDownloadDirectory: boolean;
  backupDirectory: string | null;
  dataDirectory: string;
  storeMarket: string;
  /** Closing the window leaves Greenroom running. */
  background: boolean;
  autostart: boolean;
};

/** Errors from Rust commands: `{ kind, message }`. */
export type CommandError = { kind: "message" | "signInRequired" | "canceled"; message?: string };

export function isCommandError(value: unknown): value is CommandError {
  return typeof value === "object" && value !== null && "kind" in value;
}

export function errorText(error: unknown): string {
  if (isCommandError(error)) return error.message ?? (error.kind === "canceled" ? "Canceled." : "Error.");
  if (error instanceof Error) return error.message;
  return String(error);
}

export const api = {
  restore: () => invoke<Account | null>("restore"),
  signIn: () => invoke<Account>("sign_in"),
  signOut: () => invoke<void>("sign_out"),
  profile: () => invoke<Profile>("profile"),
  capturePage: (kind: CaptureKind, cursor: PageCursor | null) =>
    invoke<CaptureChunk>("capture_page", { kind, cursor }),
  deleteCaptures: (captures: Capture[]) => invoke<DeleteOutcome>("delete_captures", { captures }),
  remote: (deviceId: string, action: RemoteAction) =>
    invoke<CommandSent>("remote_command", { deviceId, action }),
  remoteStatus: (deviceId: string, opId: string) =>
    invoke<OperationStatus>("remote_status", { deviceId, opId }),
  installedApps: (deviceId: string) => invoke<InstalledApp[]>("installed_apps", { deviceId }),
  installEvents: (deviceId: string) => invoke<InstallEvent[]>("install_events", { deviceId }),
  launchApp: (deviceId: string, productId: string) =>
    invoke<CommandSent>("launch_app", { deviceId, productId }),
  uninstallApp: (deviceId: string, instanceId: string) =>
    invoke<CommandSent>("uninstall_app", { deviceId, instanceId }),
  installApp: (deviceId: string, productId: string) =>
    invoke<CommandSent>("install_app", { deviceId, productId }),
  freshCapture: (capture: Capture) => invoke<Capture>("fresh_capture", { capture }),
  watchDownloads: (listen: (event: DownloadEvent) => void) =>
    invoke<void>("watch_downloads", { updates: demoMode ? listen : new Channel(listen) }),
  saveCaptures: (captures: Capture[]) => invoke<void>("save_captures", { captures }),
  /** Returns how many captures were queued. */
  saveMatching: (selection: CaptureSelection) => invoke<number>("save_matching", { selection }),
  retryDownload: (id: string) => invoke<void>("retry_download", { id }),
  /** Cancels one download, or all of them. */
  cancelDownloads: (id?: string) => invoke<void>("cancel_downloads", { id }),
  dismissFailed: () => invoke<void>("dismiss_failed"),
  configureBackup: (preferences: BackupPreferences) => invoke<void>("configure_backup", { preferences }),
  backUpNow: () => invoke<void>("back_up_now"),
  copyScreenshot: (capture: Capture) => invoke<void>("copy_screenshot", { capture }),
  reveal: (path: string) => invoke<void>("reveal_path", { path }),
  /** Opens a saved capture in another app. */
  openCapture: (id: string) => invoke<void>("open_capture", { id }),
  /** Goes on with a drag outside of the window. The mouse button has to be down. */
  dragCaptures: (ids: string[], grabbed: string) => invoke<void>("drag_captures", { ids, grabbed }),
  /** The backup or download folder; without a choice, the one that new captures go to. */
  openCapturesFolder: (backup?: boolean) => invoke<void>("open_captures_folder", { backup }),
  listGames: () => invoke<Game[]>("list_games"),
  gamePassIds: (tier: "essential" | "premium" | "ultimate") => invoke<string[]>("game_pass_ids", { tier }),
  gamePassDates: (ids: string[]) =>
    invoke<{ dates: Record<string, number>; titleIds: Record<string, string> }>("game_pass_dates", { ids }),
  gamePassNews: () => invoke<GamePassNews>("game_pass_news"),
  gamePassProducts: (ids: string[]) => invoke<Game[]>("game_pass_products", { ids }),
  searchStore: (query: string) => invoke<Game[]>("search_store", { query }),
  openStorePage: (productId: string) => invoke<void>("open_store_page", { productId }),
  playtime: (titleIds: string[]) => invoke<Record<string, number>>("playtime", { titleIds }),
  titleDetail: (titleId: string) => invoke<TitleDetail | null>("title_detail", { titleId }),
  achievements: (titleId: string) => invoke<Achievement[]>("achievements", { titleId }),
  listConsoles: () => invoke<Console[]>("list_consoles"),
  openStreamWindow: (consoleId: string, name: string) =>
    invoke<void>("open_stream_window", { consoleId, name }),
  getKeymap: () => invoke<KeymapData>("get_keymap"),
  saveKeymap: (keymap: KeymapData) => invoke<KeymapData>("save_keymap", { keymap }),
  settings: () => invoke<Settings>("settings"),
  chooseBackupDirectory: () => invoke<Settings | null>("choose_download_directory", { backup: true }),
  resetBackupDirectory: () => invoke<Settings>("reset_download_directory", { backup: true }),
  chooseDownloadDirectory: () => invoke<Settings | null>("choose_download_directory"),
  resetDownloadDirectory: () => invoke<Settings>("reset_download_directory"),
  setStoreMarket: (market: string) => invoke<Settings>("set_store_market", { market }),
  setBackground: (enabled: boolean) => invoke<Settings>("set_background", { enabled }),
  setAutostart: (enabled: boolean) => invoke<Settings>("set_autostart", { enabled }),
  quit: () => invoke<void>("quit"),
  revealLog: () => invoke<void>("reveal_log"),
  copyRedactedLog: () => invoke<number>("copy_redacted_log"),
  log: (line: string) => invoke<void>("log_ui", { line }).catch(() => undefined),
};

/** Signed links are treated as expired a minute early. */
export function mediaExpired(capture: Capture, now: Date = new Date()): boolean {
  if (!capture.mediaExpiry) return false;
  const expiry = new Date(capture.mediaExpiry).getTime();
  return !Number.isNaN(expiry) && expiry <= now.getTime() + 60_000;
}
