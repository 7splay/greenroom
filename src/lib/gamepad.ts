/**
 * Controller support (Steam Deck, Xbox and other standard-mapping pads):
 * D-pad / left stick move focus, A activates, B goes back, LB/RB switch sections.
 * X, Y, View and Guide are reported too, for the console remote.
 */
import type { Direction } from "./nav";

export type PadButton = "a" | "b" | "x" | "y" | "lb" | "rb" | "view" | "start" | "guide";
export type PadAction = { move: Direction } | { press: PadButton };

const BUTTONS: Record<number, PadAction> = {
  0: { press: "a" },
  1: { press: "b" },
  2: { press: "x" },
  3: { press: "y" },
  4: { press: "lb" },
  5: { press: "rb" },
  8: { press: "view" },
  9: { press: "start" },
  16: { press: "guide" },
  12: { move: "up" },
  13: { move: "down" },
  14: { move: "left" },
  15: { move: "right" },
};

const REPEAT_DELAY = 380;
const REPEAT_RATE = 110;
const STICK = 0.6;

export function watchGamepads(handler: (action: PadAction) => void): () => void {
  const held = new Map<string, number>();
  let frame = 0;

  const fire = (key: string, action: PadAction, now: number) => {
    const since = held.get(key);
    if (since === undefined) {
      held.set(key, now);
      handler(action);
    } else if ("move" in action && now - since > REPEAT_DELAY) {
      held.set(key, now - REPEAT_DELAY + REPEAT_RATE);
      handler(action);
    }
  };

  const poll = (now: number) => {
    const active = new Set<string>();
    for (const pad of navigator.getGamepads?.() ?? []) {
      if (!pad) continue;
      pad.buttons.forEach((button, index) => {
        const action = BUTTONS[index];
        if (action && button.pressed) {
          const key = `${pad.index}:b${index}`;
          active.add(key);
          fire(key, action, now);
        }
      });
      const [x = 0, y = 0] = pad.axes;
      const stick: Direction | null =
        Math.abs(x) > Math.abs(y)
          ? x > STICK
            ? "right"
            : x < -STICK
              ? "left"
              : null
          : y > STICK
            ? "down"
            : y < -STICK
              ? "up"
              : null;
      if (stick) {
        const key = `${pad.index}:s${stick}`;
        active.add(key);
        fire(key, { move: stick }, now);
      }
    }
    for (const key of held.keys()) if (!active.has(key)) held.delete(key);
    frame = requestAnimationFrame(poll);
  };

  const start = () => {
    if (!frame) frame = requestAnimationFrame(poll);
  };
  window.addEventListener("gamepadconnected", start);
  if ((navigator.getGamepads?.() ?? []).some(Boolean)) start();
  return () => {
    window.removeEventListener("gamepadconnected", start);
    cancelAnimationFrame(frame);
  };
}

// A enters and confirms, B restores the original option. Preview changes
// without emitting input/change so backup settings are saved only once.
const previews = new WeakMap<
  HTMLSelectElement,
  {
    original: HTMLOptionElement;
    cancel: () => void;
    cleanup: () => void;
  }
>();

export function handlePadSelect(select: HTMLSelectElement, action: PadAction): boolean {
  const preview = previews.get(select);
  if (!preview) {
    if (!("press" in action) || action.press !== "a" || select.matches(":disabled") || select.multiple)
      return false;
    const original = select.options[select.selectedIndex];
    if (!original) return false;
    select.dataset.padIndex = "active";
    const cancel = () => {
      const index = Array.from(select.options).indexOf(original);
      if (index >= 0) select.selectedIndex = index;
      cleanup();
    };
    const cleanup = () => {
      observer?.disconnect();
      previews.delete(select);
      delete select.dataset.padIndex;
      select.removeEventListener("blur", cancel);
      select.removeEventListener("keydown", cancel);
      select.removeEventListener("pointerdown", cancel);
      select.removeEventListener("change", cleanup);
    };
    const observer = typeof MutationObserver === "undefined" ? null : new MutationObserver(cancel);
    observer?.observe(select, { childList: true, subtree: true });
    previews.set(select, { original, cancel, cleanup });
    select.addEventListener("blur", cancel);
    select.addEventListener("keydown", cancel);
    select.addEventListener("pointerdown", cancel);
    select.addEventListener("change", cleanup);
    return true;
  }
  if (!Array.from(select.options).includes(preview.original)) {
    preview.cleanup();
    return true;
  }
  if ("move" in action) {
    const step = action.move === "up" || action.move === "left" ? -1 : 1;
    for (let i = select.selectedIndex + step; i >= 0 && i < select.options.length; i += step) {
      const option = select.options[i]!;
      if (!option.hidden && !option.matches(":disabled")) {
        select.selectedIndex = i;
        break;
      }
    }
  } else if (action.press === "b" || action.press === "a") {
    if (action.press === "b" || select.options[select.selectedIndex] === preview.original) {
      preview.cancel();
    } else {
      preview.cleanup();
      select.dispatchEvent(new Event("input", { bubbles: true }));
      select.dispatchEvent(new Event("change", { bubbles: true }));
    }
  }
  return true;
}
