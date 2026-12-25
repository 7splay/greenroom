import type { Console, Game, InstalledApp, InstallEvent, OperationStatus, RemoteAction } from "./api";
import { formatBytes, powerLabel } from "./format";
import type { PadAction } from "./gamepad";
import { isNumericTitleId } from "./games";
import { defaultBindings, formatKeyCode, resolveRemoteAction, type KeyBindings } from "./keymap";
import type { CapturedInput } from "./state.svelte";

type GameIdentity = Pick<InstalledApp, "name" | "productId" | "titleId">;

function findInstalledGame(item: GameIdentity, library: Game[]): Game | undefined {
  return library.find(
    (g) =>
      (item.titleId != null && g.titleId === item.titleId) ||
      (item.productId != null && g.productId === item.productId) ||
      g.name.localeCompare(item.name, "en", { sensitivity: "base" }) === 0,
  );
}

/**
 * Square art for an installed title from the games library.
 * xccs installedApps has no images; title history is the verified source we already have.
 */
export function installedArt(item: GameIdentity, library: Game[]): string | null {
  const match = findInstalledGame(item, library);
  return match?.square ?? match?.cover ?? null;
}

/** Ignore placeholder console dates around 2019 and impossible future activity. */
export function installedLastPlayed(item: InstalledApp, library: Game[], now = Date.now()): string | null {
  const history = findInstalledGame(item, library)?.lastPlayed;
  const played = history ? Date.parse(history) : NaN;
  const active = item.lastActive ? Date.parse(item.lastActive) : NaN;
  const validHistory = played > 0 && played <= now;
  if (active >= Date.UTC(2020, 0) && active <= now && (!validHistory || active > played))
    return item.lastActive;
  return validHistory ? (history ?? null) : null;
}

export function recentInstalledApps(items: InstalledApp[], library: Game[], now = Date.now()) {
  return items
    .map((item) => ({ item, played: installedLastPlayed(item, library, now) }))
    .sort((a, b) => (b.played ? Date.parse(b.played) : 0) - (a.played ? Date.parse(a.played) : 0));
}

/** Builds live keyboard hint pairs for the console remote from the active keymap. */
export function remoteHints(bindings: KeyBindings): Array<[string, string]> {
  const hints: Array<[string, string]> = [];
  const dpad = [bindings.dpadUp, bindings.dpadLeft, bindings.dpadDown, bindings.dpadRight]
    .filter((c): c is string => !!c)
    .map(formatKeyCode);
  if (dpad.length) hints.push([dpad.join(" "), "D-pad"]);

  const ls = [bindings.lsUp, bindings.lsLeft, bindings.lsDown, bindings.lsRight]
    .filter((c): c is string => !!c)
    .map(formatKeyCode);
  if (ls.length) hints.push([ls.join(" "), "D-pad (stick)"]);

  for (const [id, label] of [
    ["a", "A"],
    ["b", "B"],
    ["x", "X"],
    ["y", "Y"],
    ["view", "View"],
    ["menu", "Menu"],
    ["nexus", "Xbox button"],
  ] as const) {
    const code = bindings[id];
    if (code) hints.push([formatKeyCode(code), label]);
  }
  hints.push(["Esc / LB", "Stop"]);
  return hints;
}

const PAD_MAP: Record<string, RemoteAction> = {
  a: "key.A",
  b: "key.B",
  x: "key.X",
  y: "key.Y",
  view: "key.View",
  start: "key.Menu",
  guide: "key.Nexus",
  rb: "key.Nexus",
  up: "key.Up",
  down: "key.Down",
  left: "key.Left",
  right: "key.Right",
};

export type Mapped = { action: RemoteAction } | { exit: true } | { ignore: true } | null;

/**
 * Maps captured input to a console command using the active keymap.
 * Escape and LB stop passthrough so the app can always be taken back;
 * key repeats on mapped keys are ignored so one hold doesn't spam network calls.
 */
export function mapInput(input: CapturedInput, bindings: KeyBindings = defaultBindings()): Mapped {
  if (input.source === "key") {
    if (input.code === "Escape" || input.key === "Escape") return { exit: true };
    const action = resolveRemoteAction(bindings, input.code);
    if (!action) return null;
    return input.repeat ? { ignore: true } : { action };
  }
  const pad: PadAction = input.action;
  const name = "press" in pad ? pad.press : pad.move;
  if (name === "lb") return { exit: true };
  const action = PAD_MAP[name];
  return action ? { action } : null;
}

/** Why Remote Play streaming can't start on this console, or null when enabled. */
export function streamBlocked(
  device: Pick<Console, "powerState" | "remoteManagementEnabled">,
): string | null {
  if (!device.remoteManagementEnabled) return "Turn on remote features on the console first.";
  const power = powerLabel(device.powerState);
  if (power === "Off") return "The console is off. Use Sleep mode to stream remotely.";
  if (power !== "On" && power !== "Standby") return "The console must be on or in standby to stream.";
  return null;
}

export const POWER_ACTIONS = {
  "power.wakeUp": { label: "Turn on", done: "Console is turning on." },
  "power.turnOff": { label: "Turn off", done: "Console is turning off." },
  "power.reboot": { label: "Restart", done: "Console is restarting." },
} as const;
export type PowerAction = keyof typeof POWER_ACTIONS;

/**
 * Why installing or uninstalling on this console can't start, or null when it can.
 * Xbox queues installs while the console sleeps, so only "Off" and disabled remote features block.
 */
export function manageBlocked(
  device: Pick<Console, "powerState" | "remoteManagementEnabled">,
): string | null {
  if (!device.remoteManagementEnabled) return "Turn on remote features on the console first.";
  if (device.powerState === "Off") return "The console is off. Use Sleep mode to manage games remotely.";
  return null;
}

/** Confirmation text for uninstalling an installed game. */
export function uninstallPrompt(item: Pick<InstalledApp, "name" | "sizeBytes">, consoleName: string) {
  const size = formatBytes(item.sizeBytes);
  return {
    title: `Uninstall ${item.name} from ${consoleName}?`,
    body: `${size ? `This frees ${size}. ` : ""}Saves stay in the cloud, and you can reinstall it later from your library.`,
    action: "Uninstall",
    danger: true,
  };
}

/** Confirmation text for queueing an install on a console. */
export function installPrompt(gameName: string, consoleName: string) {
  return {
    title: `Install ${gameName} on ${consoleName}?`,
    body: "The console downloads it in the background, also in Sleep mode. It only works for games you own or have through Game Pass.",
    action: "Install",
  };
}

/** Confirmation text for cancelling an active or queued download on a console. */
export function cancelInstallPrompt(gameName: string, consoleName: string) {
  return {
    title: `Cancel ${gameName} download?`,
    body: `This stops and removes the download from ${consoleName}.`,
    action: "Cancel download",
    danger: true,
  };
}

type PollOptions = {
  tries?: number;
  delayMs?: number;
  stopped?: () => boolean;
  sleep?: (ms: number) => Promise<void>;
};

/** Polls an xccs operation until it settles or the tries run out ("pending"). */
export async function pollOperation(
  check: () => Promise<OperationStatus>,
  {
    tries = 10,
    delayMs = 1500,
    stopped = () => false,
    sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms)),
  }: PollOptions = {},
): Promise<OperationStatus> {
  for (let i = 0; i < tries && !stopped(); i++) {
    await sleep(delayMs);
    if (stopped()) break;
    const status = await check();
    if (status.state !== "pending") return status;
  }
  return { state: "pending", message: null };
}

const INSTALL_SENT = "Install sent";
export const PENDING_INSTALL_TIMEOUT = 24 * 60 * 60 * 1000;

export type PendingInstall = { at: number; event: InstallEvent; sending?: boolean };

function installEndedUnsuccessfully(event: InstallEvent): boolean {
  const state = event.transferState?.trim().toLowerCase();
  const kind = event.eventType.toLowerCase();
  if (kind.includes("uninstall")) {
    return kind.includes("completed") || state === "completed";
  }
  return (
    /cancel(?:ed|led|.*completed)|installfailed/.test(kind) ||
    state === "canceled" ||
    state === "cancelled" ||
    state === "failed"
  );
}

function isActiveInstall(event: InstallEvent): boolean {
  const state = event.transferState?.trim().toLowerCase();
  return (
    !installEndedUnsuccessfully(event) &&
    !/uninstall|cancel|fail|completed/i.test(event.eventType) &&
    state !== "completed" &&
    state !== "installed"
  );
}

function eventTimeMs(value: string | null): number {
  if (!value) return 0;
  const ms = Date.parse(value);
  return Number.isNaN(ms) ? 0 : ms;
}

/**
 * Keeps only active install/download events from xccs `installEvents`.
 * Deduplicates by product/instance using the latest event first so a newer
 * `Completed` or `UninstallCompleted` entry supersedes an older `InstallStarted`.
 */
export function activeInstalls(events: InstallEvent[]): InstallEvent[] {
  const latest = new Map<string, InstallEvent>();
  for (const event of events) {
    const key = (event.productId ?? event.instanceId ?? event.name).trim().toLowerCase();
    if (!key) continue;
    const existing = latest.get(key);
    if (!existing || eventTimeMs(event.eventTime) > eventTimeMs(existing.eventTime)) {
      latest.set(key, event);
    }
  }
  return [...latest.values()].filter(isActiveInstall);
}

/** Concise plain-English progress line for an active console download. */
function installStateLabel(event: InstallEvent): string {
  const rawState = (event.transferState ?? "").trim();
  const lower = rawState.toLowerCase();
  const readyToStart =
    event.readyToPlayBytes != null &&
    event.readyToPlayBytes > 0 &&
    event.streamedBytes != null &&
    event.streamedBytes >= event.readyToPlayBytes &&
    (event.totalBytes == null || event.streamedBytes < event.totalBytes);

  const activeTransfer =
    !lower ||
    lower === "downloading" ||
    lower === "installing" ||
    lower === "running" ||
    lower === "active" ||
    lower === "inprogress";
  if (readyToStart && activeTransfer) {
    return "Ready to start";
  }
  if (lower === "downloading" || lower === "running" || lower === "active" || lower === "inprogress") {
    return "Downloading";
  }
  if (lower === "queued" || lower === "pending") return "Queued";
  if (lower === "paused") return "Paused";
  return rawState || "Installing";
}

export function installStatusText(event: InstallEvent): string {
  const parts = [installStateLabel(event)];
  if (event.progress != null && Number.isFinite(event.progress)) {
    parts.push(`${Math.round(Math.max(0, Math.min(1, event.progress)) * 100)}%`);
  }
  if (event.streamedBytes != null && event.totalBytes != null && event.totalBytes > 0) {
    const done = formatBytes(event.streamedBytes);
    const total = formatBytes(event.totalBytes);
    if (done && total) parts.push(`${done} / ${total}`);
  }
  return parts.join(" · ");
}

export function installKey(deviceId: string, productId: string): string {
  return `${deviceId}:${productId.toLowerCase()}`;
}

export function findPendingInstall(
  pending: ReadonlyMap<string, PendingInstall>,
  deviceId: string,
  item: Pick<InstalledApp, "productId" | "titleId">,
): [string, PendingInstall] | undefined {
  if (item.productId) {
    const key = installKey(deviceId, item.productId);
    const exact = pending.get(key);
    if (exact) return [key, exact];
  }
  if (!item.titleId || !isNumericTitleId(item.titleId)) return;
  for (const entry of pending) {
    if (entry[0].startsWith(`${deviceId}:`) && entry[1].event.titleId === item.titleId) return entry;
  }
}

export function forgetPendingInstall(
  pending: Map<string, PendingInstall>,
  entry: [string, PendingInstall] | undefined,
) {
  if (entry && pending.get(entry[0]) === entry[1]) pending.delete(entry[0]);
}

type ConsoleInstallState =
  | { kind: "installed"; app: InstalledApp }
  | { kind: "active"; event: InstallEvent }
  | { kind: "pending" }
  | { kind: "available" };

/** A missing entry from a sleeping console is inconclusive after an install was sent. */
export function consoleInstallState(
  productId: string,
  titleId: string,
  installed: InstalledApp[] | null,
  events: InstallEvent[] | null,
  pending: PendingInstall | undefined,
  now: number,
): ConsoleInstallState | null {
  if (pending?.sending) return { kind: "pending" };
  const pid = productId.trim().toLowerCase();
  const matchesProduct = (item: InstalledApp | InstallEvent) => item.productId?.trim().toLowerCase() === pid;
  const matchesTitle = (item: InstalledApp | InstallEvent) =>
    isNumericTitleId(titleId) && item.titleId === titleId;
  const app = installed?.find(matchesProduct) ?? installed?.find(matchesTitle);
  if (app) return { kind: "installed", app };

  const latest = (events ?? [])
    .filter((event) => matchesProduct(event) || matchesTitle(event))
    .filter((event) => !pending || !event.eventTime || eventTimeMs(event.eventTime) >= pending.at)
    .sort((a, b) => eventTimeMs(b.eventTime) - eventTimeMs(a.eventTime))[0];

  if (latest && isActiveInstall(latest)) return { kind: "active", event: latest };
  if (
    latest &&
    installEndedUnsuccessfully(latest) &&
    (!pending || eventTimeMs(latest.eventTime) >= pending.at)
  ) {
    return { kind: "available" };
  }

  if (pending && (now - pending.at < PENDING_INSTALL_TIMEOUT || !installed || !events)) {
    return { kind: "pending" };
  }

  // A failed lookup cannot establish that the game is absent.
  return installed && events ? { kind: "available" } : null;
}

export function installPollDelay(events: InstallEvent[]): number {
  return events.every((event) => event.transferState === INSTALL_SENT) ? 30_000 : 5_000;
}

/** Short label for the GameDetail install button while a game is queued or downloading. */
export function installButtonText(event: InstallEvent, consoleName: string): string {
  const label = installStateLabel(event);
  const pct =
    event.progress != null && Number.isFinite(event.progress)
      ? ` · ${Math.round(Math.max(0, Math.min(1, event.progress)) * 100)}%`
      : "";
  return `${label} on ${consoleName}${pct}`;
}
