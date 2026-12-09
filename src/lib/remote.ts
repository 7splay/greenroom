import type { Game, InstalledApp, RemoteAction } from "./api";
import type { PadAction } from "./gamepad";
import type { CapturedInput } from "./state.svelte";

/**
 * Square art for an installed title from the games library.
 * xccs installedApps has no images; title history is the verified source we already have.
 */
export function installedArt(item: InstalledApp, library: Game[]): string | null {
  const match = library.find(
    (g) => (item.titleId != null && g.titleId === item.titleId) || g.name === item.name,
  );
  return match?.square ?? match?.cover ?? null;
}

/** Keyboard shortcuts while the remote has input passthrough on. */
export const KEY_MAP: Record<string, RemoteAction> = {
  ArrowUp: "key.Up",
  ArrowDown: "key.Down",
  ArrowLeft: "key.Left",
  ArrowRight: "key.Right",
  Enter: "key.A",
  " ": "key.A",
  Backspace: "key.B",
  x: "key.X",
  y: "key.Y",
  v: "key.View",
  m: "key.Menu",
  g: "key.Nexus",
  h: "shell.home",
  p: "media.play",
  "[": "media.previous",
  "]": "media.next",
  "-": "audio.volumeDown",
  "=": "audio.volumeUp",
  "+": "audio.volumeUp",
};

export const KEY_HINTS: Array<[string, string]> = [
  ["Arrows", "D-pad"],
  ["Enter", "A"],
  ["Backspace", "B"],
  ["X / Y", "X / Y"],
  ["V / M", "View / Menu"],
  ["G", "Xbox button"],
  ["- / =", "Volume"],
  ["Esc / LB", "Stop"],
];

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

export type Mapped = { action: RemoteAction } | { exit: true } | null;

/**
 * Maps captured input to a console command. Escape and LB stop passthrough so the
 * app can always be taken back; anything unmapped is left for the app.
 */
export function mapInput(input: CapturedInput): Mapped {
  if (input.source === "key") {
    if (input.key === "Escape") return { exit: true };
    const action = KEY_MAP[input.key] ?? KEY_MAP[input.key.toLowerCase()];
    return action ? { action } : null;
  }
  const pad: PadAction = input.action;
  const name = "press" in pad ? pad.press : pad.move;
  if (name === "lb") return { exit: true };
  const action = PAD_MAP[name];
  return action ? { action } : null;
}

export const POWER_ACTIONS = {
  "power.wakeUp": { label: "Turn on", done: "Console is turning on." },
  "power.turnOff": { label: "Turn off", done: "Console is turning off." },
  "power.reboot": { label: "Restart", done: "Console is restarting." },
} as const;
export type PowerAction = keyof typeof POWER_ACTIONS;
