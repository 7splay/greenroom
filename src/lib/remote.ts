import type { Console, Game, InstalledApp, OperationStatus, RemoteAction } from "./api";
import { formatBytes, powerLabel } from "./format";
import type { PadAction } from "./gamepad";
import { defaultBindings, formatKeyCode, resolveRemoteAction, type KeyBindings } from "./keymap";
import type { CapturedInput } from "./state.svelte";

function findInstalledGame(item: InstalledApp, library: Game[]): Game | undefined {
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
export function installedArt(item: InstalledApp, library: Game[]): string | null {
  const match = findInstalledGame(item, library);
  return match?.square ?? match?.cover ?? null;
}

/**
 * Last-played timestamp for an installed title from title history.
 * Deliberately ignores xccs installedApps.lastActiveTime, which Xbox often reports as a stale sentinel (~2019).
 */
export function installedLastPlayed(item: InstalledApp, library: Game[]): string | null {
  return findInstalledGame(item, library)?.lastPlayed ?? null;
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
