import { resolveAction, SWITCH_ACTIONS, type ControlAction, type KeyBindings } from "./keymap";
import { isTextField } from "./nav";

export const VIRTUAL_GAMEPAD_ID = "Greenroom Virtual Controller (STANDARD GAMEPAD)";

export type VirtualButtonState = {
  pressed: boolean;
  touched: boolean;
  value: number;
};

export type VirtualGamepadSnapshot = {
  id: string;
  index: number;
  connected: boolean;
  mapping: "standard";
  timestamp: number;
  axes: [number, number, number, number];
  buttons: VirtualButtonState[];
  vibrationActuator: null;
  hapticActuators: readonly never[];
};

/** W3C Standard Gamepad button index layout (0..16). */
export const BUTTON_ACTIONS: readonly (ControlAction | null)[] = [
  "a", // 0
  "b", // 1
  "x", // 2
  "y", // 3
  "lb", // 4
  "rb", // 5
  "lt", // 6
  "rt", // 7
  "view", // 8
  "menu", // 9
  "lsClick", // 10
  "rsClick", // 11
  "dpadUp", // 12
  "dpadDown", // 13
  "dpadLeft", // 14
  "dpadRight", // 15
  "nexus", // 16
];

export function normalizeStick(x: number, y: number): [number, number] {
  if (x === 0 && y === 0) return [0, 0];
  const mag = Math.hypot(x, y);
  return mag <= 1 ? [x, y] : [x / mag, y / mag];
}

function isActionHeld(heldCodes: ReadonlySet<string>, bindings: KeyBindings, action: ControlAction): boolean {
  const code = bindings[action];
  return code != null && heldCodes.has(code);
}

/** Computes W3C axes `[lx, ly, rx, ry]` where up is -1 and diagonals have magnitude <= 1. */
export function computeGamepadAxes(
  heldCodes: ReadonlySet<string>,
  bindings: KeyBindings,
): [number, number, number, number] {
  const lxRaw =
    (isActionHeld(heldCodes, bindings, "lsRight") ? 1 : 0) -
    (isActionHeld(heldCodes, bindings, "lsLeft") ? 1 : 0);
  const lyRaw =
    (isActionHeld(heldCodes, bindings, "lsDown") ? 1 : 0) -
    (isActionHeld(heldCodes, bindings, "lsUp") ? 1 : 0);
  const rxRaw =
    (isActionHeld(heldCodes, bindings, "rsRight") ? 1 : 0) -
    (isActionHeld(heldCodes, bindings, "rsLeft") ? 1 : 0);
  const ryRaw =
    (isActionHeld(heldCodes, bindings, "rsDown") ? 1 : 0) -
    (isActionHeld(heldCodes, bindings, "rsUp") ? 1 : 0);
  const [lx, ly] = normalizeStick(lxRaw, lyRaw);
  const [rx, ry] = normalizeStick(rxRaw, ryRaw);
  return [lx, ly, rx, ry];
}

/** Computes fresh W3C standard button objects (0..16). Triggers set pressed: true, value: 1. */
export function computeGamepadButtons(
  heldCodes: ReadonlySet<string>,
  bindings: KeyBindings,
): VirtualButtonState[] {
  return BUTTON_ACTIONS.map((action) => {
    const pressed = action != null && isActionHeld(heldCodes, bindings, action);
    return { pressed, touched: pressed, value: pressed ? 1 : 0 };
  });
}

export function buildVirtualGamepad(
  heldCodes: ReadonlySet<string>,
  bindings: KeyBindings,
  index: number,
  timestamp: number,
): VirtualGamepadSnapshot {
  return {
    id: VIRTUAL_GAMEPAD_ID,
    index,
    connected: true,
    mapping: "standard",
    timestamp,
    axes: computeGamepadAxes(heldCodes, bindings),
    buttons: computeGamepadButtons(heldCodes, bindings),
    vibrationActuator: null,
    hapticActuators: [],
  };
}

/** Inserts the virtual gamepad into the first free slot so real controllers keep working. */
export function mergeGamepads<T extends { connected?: boolean } | null>(
  nativeList: ArrayLike<T> | null | undefined,
  buildPad: (slot: number) => T,
): Array<T | null> {
  const out: Array<T | null> = nativeList ? Array.from(nativeList) : [];
  let slot = out.findIndex((pad) => !pad || pad.connected === false);
  if (slot === -1) {
    slot = out.length;
    out.push(null);
  }
  out[slot] = buildPad(slot);
  return out;
}

export function isMappedGamepadCode(bindings: KeyBindings, code: string): boolean {
  if (!code || code === "Escape") return false;
  const action = resolveAction(bindings, code);
  return action !== null && !SWITCH_ACTIONS.has(action);
}

export type VirtualGamepadController = {
  isEnabled: () => boolean;
  isBadgeHidden: () => boolean;
  setEnabled: (next: boolean) => void;
  toggle: () => void;
  setBindings: (next: KeyBindings) => void;
  destroy: () => void;
};

function dispatchGamepadEvent(
  type: "gamepadconnected" | "gamepaddisconnected",
  gamepad: VirtualGamepadSnapshot,
) {
  const event = new Event(type);
  Object.defineProperty(event, "gamepad", { value: gamepad });
  window.dispatchEvent(event);
}

/**
 * Installs a virtual W3C gamepad onto `navigator.getGamepads()` for local/demo testing.
 * Keeps physical controllers intact and releases all held keys on blur or visibility hide.
 */
export function installVirtualGamepadDriver(
  initialBindings: KeyBindings,
  onStateChange?: (enabled: boolean) => void,
  onBadgeChange?: (hidden: boolean) => void,
): VirtualGamepadController {
  let bindings = initialBindings;
  let enabled = false;
  let badgeHidden = false;
  let lastTimestamp = 0;
  let activeSlot = 0;
  const held = new Set<string>();

  const nextTimestamp = () => {
    const now = performance.now();
    lastTimestamp = Math.max(lastTimestamp + 0.001, now);
    return lastTimestamp;
  };

  const nativeDescriptor =
    Object.getOwnPropertyDescriptor(Navigator.prototype, "getGamepads") ??
    Object.getOwnPropertyDescriptor(navigator, "getGamepads");
  const nativeGetGamepads = navigator.getGamepads?.bind(navigator);

  const patchedGetGamepads = function () {
    const native = nativeGetGamepads ? nativeGetGamepads() : [];
    if (!enabled) return Array.from(native ?? []);
    return mergeGamepads(native as ArrayLike<Gamepad | null>, (slot) => {
      activeSlot = slot;
      return buildVirtualGamepad(held, bindings, slot, nextTimestamp()) as unknown as Gamepad;
    }) as Array<Gamepad | null>;
  };

  try {
    Object.defineProperty(navigator, "getGamepads", {
      configurable: true,
      value: patchedGetGamepads,
    });
  } catch {
    Object.defineProperty(Navigator.prototype, "getGamepads", {
      configurable: true,
      value: patchedGetGamepads,
    });
  }

  const releaseAll = () => {
    held.clear();
  };

  const setEnabled = (next: boolean) => {
    if (enabled === next) return;
    enabled = next;
    if (enabled) {
      const native = nativeGetGamepads ? Array.from(nativeGetGamepads() ?? []) : [];
      const free = native.findIndex((p) => !p || !p.connected);
      activeSlot = free === -1 ? native.length : free;
      dispatchGamepadEvent(
        "gamepadconnected",
        buildVirtualGamepad(held, bindings, activeSlot, nextTimestamp()),
      );
    } else {
      releaseAll();
      dispatchGamepadEvent("gamepaddisconnected", {
        ...buildVirtualGamepad(held, bindings, activeSlot, nextTimestamp()),
        connected: false,
      });
    }
    onStateChange?.(enabled);
  };

  const hasUnboundSystemModifier = (event: KeyboardEvent) => {
    if (event.metaKey && !event.code.startsWith("Meta")) return true;
    if (
      event.ctrlKey &&
      !event.code.startsWith("Control") &&
      !held.has("ControlLeft") &&
      !held.has("ControlRight")
    ) {
      return true;
    }
    if (event.altKey && !event.code.startsWith("Alt") && !held.has("AltLeft") && !held.has("AltRight")) {
      return true;
    }
    return false;
  };

  const onKeyEvent = (event: KeyboardEvent) => {
    if (event.code === "Escape" || event.key === "Escape") return;

    // Always release held keys on keyup so a modifier or focus shift can never leave one stuck.
    if (event.type === "keyup" && held.has(event.code)) {
      held.delete(event.code);
      if (enabled) {
        event.preventDefault();
        event.stopImmediatePropagation();
      }
      return;
    }

    const target =
      (typeof event.composedPath === "function" ? event.composedPath()[0] : null) ?? event.target;
    if (isTextField(target)) return;

    const toggleCode = bindings.toggle;
    if (toggleCode && event.code === toggleCode && !event.metaKey && !event.ctrlKey && !event.altKey) {
      if (event.type === "keydown" && !event.repeat) {
        event.preventDefault();
        event.stopImmediatePropagation();
        setEnabled(!enabled);
      } else if (enabled) {
        event.preventDefault();
        event.stopImmediatePropagation();
      }
      return;
    }

    if (!enabled) return;
    if (hasUnboundSystemModifier(event)) return;

    if (bindings.badge && event.code === bindings.badge) {
      event.preventDefault();
      event.stopImmediatePropagation();
      if (event.type === "keydown" && !event.repeat) {
        badgeHidden = !badgeHidden;
        onBadgeChange?.(badgeHidden);
      }
      return;
    }

    if (!isMappedGamepadCode(bindings, event.code)) return;

    event.preventDefault();
    event.stopImmediatePropagation();
    if (event.type === "keydown") {
      if (!event.repeat) held.add(event.code);
    } else if (event.type === "keyup") {
      held.delete(event.code);
    }
  };

  const onVisibilityChange = () => {
    if (document.hidden) releaseAll();
  };

  window.addEventListener("keydown", onKeyEvent, true);
  window.addEventListener("keyup", onKeyEvent, true);
  window.addEventListener("keypress", onKeyEvent, true);
  window.addEventListener("blur", releaseAll);
  window.addEventListener("pagehide", releaseAll);
  document.addEventListener("visibilitychange", onVisibilityChange);

  return {
    isEnabled: () => enabled,
    isBadgeHidden: () => badgeHidden,
    setEnabled,
    toggle: () => setEnabled(!enabled),
    setBindings: (next) => {
      bindings = next;
      releaseAll();
    },
    destroy: () => {
      setEnabled(false);
      window.removeEventListener("keydown", onKeyEvent, true);
      window.removeEventListener("keyup", onKeyEvent, true);
      window.removeEventListener("keypress", onKeyEvent, true);
      window.removeEventListener("blur", releaseAll);
      window.removeEventListener("pagehide", releaseAll);
      document.removeEventListener("visibilitychange", onVisibilityChange);
      if (nativeDescriptor) {
        Object.defineProperty(Navigator.prototype, "getGamepads", nativeDescriptor);
      }
      try {
        delete (navigator as unknown as Record<string, unknown>).getGamepads;
      } catch {
        // Ignore if non-configurable.
      }
    },
  };
}
