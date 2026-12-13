import { describe, expect, it } from "vitest";
import { defaultBindings } from "./keymap";
import {
  buildVirtualGamepad,
  computeGamepadAxes,
  computeGamepadButtons,
  isMappedGamepadCode,
  mergeGamepads,
  normalizeStick,
  VIRTUAL_GAMEPAD_ID,
} from "./virtual-gamepad";

describe("normalizeStick", () => {
  it("leaves cardinal and zero vectors intact and normalizes diagonals to <= 1", () => {
    expect(normalizeStick(0, 0)).toEqual([0, 0]);
    expect(normalizeStick(1, 0)).toEqual([1, 0]);
    expect(normalizeStick(0, -1)).toEqual([0, -1]);
    const [x, y] = normalizeStick(1, -1);
    expect(Math.hypot(x, y)).toBeCloseTo(1, 6);
    expect(x).toBeCloseTo(Math.SQRT1_2, 6);
    expect(y).toBeCloseTo(-Math.SQRT1_2, 6);
  });
});

describe("computeGamepadAxes", () => {
  const bindings = defaultBindings();

  it("maps left and right sticks with up = -1 and diagonal normalization", () => {
    expect(computeGamepadAxes(new Set(["KeyW"]), bindings)).toEqual([0, -1, 0, 0]);
    const diagLeft = computeGamepadAxes(new Set(["KeyS", "KeyD"]), bindings);
    expect(diagLeft[0]).toBeCloseTo(Math.SQRT1_2, 6);
    expect(diagLeft[1]).toBeCloseTo(Math.SQRT1_2, 6);
    expect(diagLeft.slice(2)).toEqual([0, 0]);
    const diagRight = computeGamepadAxes(new Set(["KeyI", "KeyJ"]), bindings);
    expect(diagRight.slice(0, 2)).toEqual([0, 0]);
    expect(diagRight[2]).toBeCloseTo(-Math.SQRT1_2, 6);
    expect(diagRight[3]).toBeCloseTo(-Math.SQRT1_2, 6);
    // Opposing directions cancel out cleanly.
    expect(computeGamepadAxes(new Set(["KeyA", "KeyD"]), bindings)).toEqual([0, 0, 0, 0]);
  });
});

describe("computeGamepadButtons", () => {
  const bindings = defaultBindings();

  it("produces 17 W3C buttons with fresh objects and trigger values", () => {
    const first = computeGamepadButtons(
      new Set(["Space", "ShiftLeft", "Semicolon", "BracketLeft", "KeyN", "ArrowUp"]),
      bindings,
    );
    const second = computeGamepadButtons(new Set(), bindings);

    expect(first).toHaveLength(17);
    expect(first[0]).toEqual({ pressed: true, touched: true, value: 1 }); // A
    expect(first[4]).toEqual({ pressed: true, touched: true, value: 1 }); // LB
    expect(first[6]).toEqual({ pressed: true, touched: true, value: 1 }); // LT
    expect(first[7]).toEqual({ pressed: true, touched: true, value: 1 }); // RT
    expect(first[12]).toEqual({ pressed: true, touched: true, value: 1 }); // D-pad Up
    expect(first[16]).toEqual({ pressed: true, touched: true, value: 1 }); // Nexus
    expect(first[1]).toEqual({ pressed: false, touched: false, value: 0 }); // B
    expect(first).not.toBe(second);
    expect(first[0]).not.toBe(second[0]);
  });

  it("supports custom stick-click bindings", () => {
    const custom = { ...bindings, lsClick: "KeyQ", rsClick: "KeyE" };
    const buttons = computeGamepadButtons(new Set(["KeyQ", "KeyE"]), custom);
    expect(buttons[10]).toEqual({ pressed: true, touched: true, value: 1 });
    expect(buttons[11]).toEqual({ pressed: true, touched: true, value: 1 });
  });
});

describe("buildVirtualGamepad and mergeGamepads", () => {
  it("preserves physical gamepads and picks the first open slot", () => {
    const bindings = defaultBindings();
    const realPad = { id: "Xbox Wireless Controller", index: 0, connected: true };
    const list = mergeGamepads([realPad, null, null, null], (slot) =>
      buildVirtualGamepad(new Set(["Space"]), bindings, slot, 123.4),
    );
    expect(list[0]).toBe(realPad);
    expect(list[1]?.id).toBe(VIRTUAL_GAMEPAD_ID);
    expect((list[1] as ReturnType<typeof buildVirtualGamepad>).index).toBe(1);
    expect((list[1] as ReturnType<typeof buildVirtualGamepad>).mapping).toBe("standard");
  });

  it("never treats Escape, toggle or badge as a mapped gamepad button", () => {
    const bindings = defaultBindings();
    expect(isMappedGamepadCode(bindings, "Escape")).toBe(false);
    expect(isMappedGamepadCode(bindings, "F8")).toBe(false);
    expect(isMappedGamepadCode(bindings, "F9")).toBe(false);
    expect(isMappedGamepadCode(bindings, "KeyW")).toBe(true);
  });
});
