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
