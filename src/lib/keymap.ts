import type { RemoteAction, RemoteKey } from "./api";

export const KEYMAP_VERSION = 1;
export const RESERVED_CODES = new Set(["Escape"]);

export type ControlAction =
  | "lsUp"
  | "lsLeft"
  | "lsDown"
  | "lsRight"
  | "rsUp"
  | "rsLeft"
  | "rsDown"
  | "rsRight"
  | "lt"
  | "rt"
  | "lb"
  | "rb"
  | "dpadUp"
  | "dpadDown"
  | "dpadLeft"
  | "dpadRight"
  | "a"
  | "b"
  | "x"
  | "y"
  | "nexus"
  | "view"
  | "menu"
  | "lsClick"
  | "rsClick"
  | "toggle"
  | "badge";

export type ControlGroup =
  "buttons" | "dpad" | "leftStick" | "rightStick" | "bumpersTriggers" | "stickClicks" | "streaming";

export type ControlActionMeta = {
  id: ControlAction;
  label: string;
  group: ControlGroup;
  defaultCode: string | null;
  remoteKey?: RemoteKey;
  streamingOnly: boolean;
};

export const CONTROL_GROUPS: Array<{ id: ControlGroup; title: string; note?: string }> = [
  { id: "buttons", title: "Face & system buttons" },
  { id: "dpad", title: "D-pad" },
  {
    id: "leftStick",
    title: "Left stick",
    note: "Drives the D-pad in the console remote; full analog in streaming.",
  },
  { id: "rightStick", title: "Right stick", note: "Streaming only." },
  { id: "bumpersTriggers", title: "Bumpers & triggers", note: "Streaming only." },
  { id: "stickClicks", title: "Stick clicks", note: "Streaming only." },
  {
    id: "streaming",
    title: "Streaming",
    note: "Keyboard-as-controller switches in the Remote Play window.",
  },
];

export const CONTROL_ACTIONS: readonly ControlActionMeta[] = [
  { id: "a", label: "A", group: "buttons", defaultCode: "Space", remoteKey: "A", streamingOnly: false },
  { id: "b", label: "B", group: "buttons", defaultCode: "KeyB", remoteKey: "B", streamingOnly: false },
  { id: "x", label: "X", group: "buttons", defaultCode: "KeyX", remoteKey: "X", streamingOnly: false },
  { id: "y", label: "Y", group: "buttons", defaultCode: "KeyY", remoteKey: "Y", streamingOnly: false },
  {
    id: "view",
    label: "View",
    group: "buttons",
    defaultCode: "KeyV",
    remoteKey: "View",
    streamingOnly: false,
  },
  {
    id: "menu",
    label: "Menu",
    group: "buttons",
    defaultCode: "KeyM",
    remoteKey: "Menu",
    streamingOnly: false,
  },
  {
    id: "nexus",
    label: "Xbox button",
    group: "buttons",
    defaultCode: "KeyN",
    remoteKey: "Nexus",
    streamingOnly: false,
  },

  {
    id: "dpadUp",
    label: "D-pad up",
    group: "dpad",
    defaultCode: "ArrowUp",
    remoteKey: "Up",
    streamingOnly: false,
  },
  {
    id: "dpadDown",
    label: "D-pad down",
    group: "dpad",
    defaultCode: "ArrowDown",
    remoteKey: "Down",
    streamingOnly: false,
  },
  {
    id: "dpadLeft",
    label: "D-pad left",
    group: "dpad",
    defaultCode: "ArrowLeft",
    remoteKey: "Left",
    streamingOnly: false,
  },
  {
    id: "dpadRight",
    label: "D-pad right",
    group: "dpad",
    defaultCode: "ArrowRight",
    remoteKey: "Right",
    streamingOnly: false,
  },

  {
    id: "lsUp",
    label: "Left stick up",
    group: "leftStick",
    defaultCode: "KeyW",
    remoteKey: "Up",
    streamingOnly: false,
  },
  {
    id: "lsLeft",
    label: "Left stick left",
    group: "leftStick",
    defaultCode: "KeyA",
    remoteKey: "Left",
    streamingOnly: false,
  },
  {
    id: "lsDown",
    label: "Left stick down",
    group: "leftStick",
    defaultCode: "KeyS",
    remoteKey: "Down",
    streamingOnly: false,
  },
  {
    id: "lsRight",
    label: "Left stick right",
    group: "leftStick",
    defaultCode: "KeyD",
    remoteKey: "Right",
    streamingOnly: false,
  },

  { id: "rsUp", label: "Right stick up", group: "rightStick", defaultCode: "KeyI", streamingOnly: true },
  { id: "rsLeft", label: "Right stick left", group: "rightStick", defaultCode: "KeyJ", streamingOnly: true },
  { id: "rsDown", label: "Right stick down", group: "rightStick", defaultCode: "KeyK", streamingOnly: true },
  {
    id: "rsRight",
    label: "Right stick right",
    group: "rightStick",
    defaultCode: "KeyL",
    streamingOnly: true,
  },

  { id: "lb", label: "LB", group: "bumpersTriggers", defaultCode: "BracketLeft", streamingOnly: true },
  { id: "rb", label: "RB", group: "bumpersTriggers", defaultCode: "BracketRight", streamingOnly: true },
  { id: "lt", label: "LT", group: "bumpersTriggers", defaultCode: "ShiftLeft", streamingOnly: true },
  { id: "rt", label: "RT", group: "bumpersTriggers", defaultCode: "Semicolon", streamingOnly: true },

  {
    id: "lsClick",
    label: "Left stick click (LS)",
    group: "stickClicks",
    defaultCode: null,
    streamingOnly: true,
  },
  {
    id: "rsClick",
    label: "Right stick click (RS)",
    group: "stickClicks",
    defaultCode: null,
    streamingOnly: true,
  },

  {
    id: "toggle",
    label: "Toggle keyboard controller",
    group: "streaming",
    defaultCode: "F8",
    streamingOnly: true,
  },
  {
    id: "badge",
    label: "Show or hide controller badge",
    group: "streaming",
    defaultCode: "F9",
    streamingOnly: true,
  },
];

/** Actions that control the virtual controller itself rather than pressing a gamepad input. */
export const SWITCH_ACTIONS: ReadonlySet<ControlAction> = new Set(["toggle", "badge"]);

export const ACTION_META: Record<ControlAction, ControlActionMeta> = Object.fromEntries(
  CONTROL_ACTIONS.map((meta) => [meta.id, meta]),
) as Record<ControlAction, ControlActionMeta>;

export type KeyBindings = Record<ControlAction, string | null>;
export type KeymapData = { version: number; bindings: KeyBindings };

export function defaultBindings(): KeyBindings {
  return Object.fromEntries(CONTROL_ACTIONS.map((a) => [a.id, a.defaultCode])) as KeyBindings;
}

export function defaultKeymap(): KeymapData {
  return { version: KEYMAP_VERSION, bindings: defaultBindings() };
}

export function isReservedCode(code: string): boolean {
  return !code.trim() || RESERVED_CODES.has(code);
}

/**
 * Validates and normalizes persisted keymap data. Falls back to defaults on
 * unsupported versions, malformed objects, or non-string bindings.
 */
export function parseKeymap(raw: unknown): KeymapData {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return defaultKeymap();
  const obj = raw as { version?: unknown; bindings?: unknown };
  if (
    obj.version !== KEYMAP_VERSION ||
    !obj.bindings ||
    typeof obj.bindings !== "object" ||
    Array.isArray(obj.bindings)
  ) {
    return defaultKeymap();
  }
  const source = obj.bindings as Record<string, unknown>;
  const defaults = defaultBindings();
  const next = { ...defaults };
  const used = new Set<string>();

  for (const meta of CONTROL_ACTIONS) {
    if (!(meta.id in source)) continue;
    const value = source[meta.id];
    if (value === null) {
      next[meta.id] = null;
      continue;
    }
    if (typeof value !== "string") {
      return defaultKeymap();
    }
    if (!isReservedCode(value) && !used.has(value)) {
      next[meta.id] = value;
      used.add(value);
    } else if (meta.defaultCode && !used.has(meta.defaultCode)) {
      next[meta.id] = meta.defaultCode;
      used.add(meta.defaultCode);
    } else {
      next[meta.id] = null;
    }
  }

  // Ensure defaults that weren't explicitly overridden don't collide with custom bindings.
  for (const meta of CONTROL_ACTIONS) {
    if (meta.id in source) continue;
    const def = next[meta.id];
    if (def && used.has(def)) {
      next[meta.id] = null;
    } else if (def) {
      used.add(def);
    }
  }

  return { version: KEYMAP_VERSION, bindings: next };
}

export function findConflict(
  bindings: KeyBindings,
  action: ControlAction,
  code: string,
): ControlAction | null {
  if (!code) return null;
  for (const meta of CONTROL_ACTIONS) {
    if (meta.id !== action && bindings[meta.id] === code) return meta.id;
  }
  return null;
}

export function setBinding(bindings: KeyBindings, action: ControlAction, code: string | null): KeyBindings {
  if (code !== null && isReservedCode(code)) return bindings;
  return { ...bindings, [action]: code };
}

/** Assigns `code` to `action`, moving `action`'s previous key to whichever action held `code`. */
export function swapBinding(bindings: KeyBindings, action: ControlAction, code: string): KeyBindings {
  if (isReservedCode(code)) return bindings;
  const conflict = findConflict(bindings, action, code);
  const next = { ...bindings, [action]: code };
  if (conflict) {
    next[conflict] = bindings[action];
  }
  return next;
}

export function resetActionBinding(
  bindings: KeyBindings,
  action: ControlAction,
): { bindings: KeyBindings; conflict: ControlAction | null } {
  const def = ACTION_META[action].defaultCode;
  if (def) {
    const conflict = findConflict(bindings, action, def);
    if (conflict) return { bindings, conflict };
  }
  return { bindings: { ...bindings, [action]: def }, conflict: null };
}

export function resolveAction(bindings: KeyBindings, code: string): ControlAction | null {
  if (!code) return null;
  for (const meta of CONTROL_ACTIONS) {
    if (bindings[meta.id] === code) return meta.id;
  }
  return null;
}

export function resolveRemoteAction(bindings: KeyBindings, code: string): RemoteAction | null {
  const action = resolveAction(bindings, code);
  if (!action) return null;
  const key = ACTION_META[action].remoteKey;
  return key ? (`key.${key}` as RemoteAction) : null;
}

const KEY_LABELS: Record<string, string> = {
  Space: "Space",
  ShiftLeft: "Left Shift",
  ShiftRight: "Right Shift",
  ControlLeft: "Left Ctrl",
  ControlRight: "Right Ctrl",
  AltLeft: "Left Alt",
  AltRight: "Right Alt",
  MetaLeft: "Left Cmd",
  MetaRight: "Right Cmd",
  ArrowUp: "↑",
  ArrowDown: "↓",
  ArrowLeft: "←",
  ArrowRight: "→",
  Enter: "Enter",
  NumpadEnter: "Num Enter",
  Backspace: "Backspace",
  Tab: "Tab",
  CapsLock: "Caps Lock",
  Semicolon: ";",
  BracketLeft: "[",
  BracketRight: "]",
  Backslash: "\\",
  Quote: "'",
  Comma: ",",
  Period: ".",
  Slash: "/",
  Minus: "-",
  Equal: "=",
  Backquote: "`",
};

export function formatKeyCode(code: string | null | undefined): string {
  if (!code) return "Unbound";
  if (KEY_LABELS[code]) return KEY_LABELS[code];
  if (code.startsWith("Key") && code.length === 4) return code.slice(3);
  if (code.startsWith("Digit") && code.length === 6) return code.slice(5);
  if (code.startsWith("Numpad")) return `Num ${code.slice(6)}`;
  return code;
}

const SHORT_KEY_LABELS: Record<string, string> = {
  ShiftLeft: "LShift",
  ShiftRight: "RShift",
  ControlLeft: "LCtrl",
  ControlRight: "RCtrl",
  AltLeft: "LAlt",
  AltRight: "RAlt",
  MetaLeft: "LCmd",
  MetaRight: "RCmd",
  Backspace: "Bksp",
  CapsLock: "Caps",
  NumpadEnter: "Num↵",
};

/** Compact label for on-controller key badges; returns empty string when unbound. */
export function formatShortKeyCode(code: string | null | undefined): string {
  if (!code) return "";
  if (SHORT_KEY_LABELS[code]) return SHORT_KEY_LABELS[code];
  return formatKeyCode(code);
}
