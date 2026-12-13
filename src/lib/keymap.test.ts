import { describe, expect, it } from "vitest";
import {
  CONTROL_ACTIONS,
  defaultBindings,
  defaultKeymap,
  findConflict,
  formatKeyCode,
  formatShortKeyCode,
  isReservedCode,
  KEYMAP_VERSION,
  parseKeymap,
  resetActionBinding,
  resolveAction,
  resolveRemoteAction,
  setBinding,
  swapBinding,
} from "./keymap";

describe("keymap defaults", () => {
  it("has unique default bindings and unbound stick clicks", () => {
    const bindings = defaultBindings();
    const bound = Object.values(bindings).filter((v): v is string => v !== null);
    expect(new Set(bound).size).toBe(bound.length);
    expect(bindings.lsUp).toBe("KeyW");
    expect(bindings.lsLeft).toBe("KeyA");
    expect(bindings.lsDown).toBe("KeyS");
    expect(bindings.lsRight).toBe("KeyD");
    expect(bindings.rsUp).toBe("KeyI");
    expect(bindings.rsLeft).toBe("KeyJ");
    expect(bindings.rsDown).toBe("KeyK");
    expect(bindings.rsRight).toBe("KeyL");
    expect(bindings.lt).toBe("ShiftLeft");
    expect(bindings.rt).toBe("Semicolon");
    expect(bindings.lb).toBe("BracketLeft");
    expect(bindings.rb).toBe("BracketRight");
    expect(bindings.a).toBe("Space");
    expect(bindings.b).toBe("KeyB");
    expect(bindings.x).toBe("KeyX");
    expect(bindings.y).toBe("KeyY");
    expect(bindings.nexus).toBe("KeyN");
    expect(bindings.view).toBe("KeyV");
    expect(bindings.menu).toBe("KeyM");
    expect(bindings.lsClick).toBeNull();
    expect(bindings.rsClick).toBeNull();
    expect(bindings.toggle).toBe("F8");
    expect(bindings.badge).toBe("F9");
    expect(bound).not.toContain("Escape");
    expect(CONTROL_ACTIONS.length).toBe(Object.keys(bindings).length);
  });
});

describe("parseKeymap", () => {
  it("falls back to defaults on invalid or old data", () => {
    expect(parseKeymap(null)).toEqual(defaultKeymap());
    expect(parseKeymap("bad")).toEqual(defaultKeymap());
    expect(parseKeymap({ version: 0, bindings: { a: "KeyQ" } })).toEqual(defaultKeymap());
    expect(parseKeymap({ version: KEYMAP_VERSION, bindings: { a: 42 } })).toEqual(defaultKeymap());
  });

  it("preserves valid custom bindings and unbinds", () => {
    const parsed = parseKeymap({
      version: KEYMAP_VERSION,
      bindings: { ...defaultBindings(), a: "KeyE", lsClick: "KeyQ", b: null },
    });
    expect(parsed.bindings.a).toBe("KeyE");
    expect(parsed.bindings.lsClick).toBe("KeyQ");
    expect(parsed.bindings.b).toBeNull();
  });

  it("ignores reserved Escape and prevents duplicate collisions in persisted bindings", () => {
    const parsed = parseKeymap({
      version: KEYMAP_VERSION,
      bindings: { ...defaultBindings(), a: "Escape", b: "Space" },
    });
    expect(parsed.bindings.a).toBe("Space");
    expect(parsed.bindings.b).toBe("KeyB");
    const bound = Object.values(parsed.bindings).filter((v): v is string => v !== null);
    expect(new Set(bound).size).toBe(bound.length);
  });
});

describe("conflicts, swapping and resetting", () => {
  it("rejects Escape as reserved", () => {
    expect(isReservedCode("Escape")).toBe(true);
    const base = defaultBindings();
    expect(setBinding(base, "a", "Escape").a).toBe("Space");
    expect(swapBinding(base, "a", "Escape").a).toBe("Space");
  });

  it("detects conflicts and swaps keys cleanly", () => {
    const base = defaultBindings();
    expect(findConflict(base, "a", "KeyB")).toBe("b");
    expect(findConflict(base, "a", "Space")).toBeNull();
    const swapped = swapBinding(base, "a", "KeyB");
    expect(swapped.a).toBe("KeyB");
    expect(swapped.b).toBe("Space");
  });

  it("reports conflict on reset when another action holds the default", () => {
    const modified = swapBinding(defaultBindings(), "a", "KeyB");
    const attempt = resetActionBinding(modified, "a");
    expect(attempt.conflict).toBe("b");
    expect(attempt.bindings).toBe(modified);

    const swappedBack = swapBinding(modified, "a", "Space");
    expect(swappedBack.a).toBe("Space");
    expect(swappedBack.b).toBe("KeyB");
  });
});

describe("resolveAction & resolveRemoteAction", () => {
  it("maps physical codes for remote and drives d-pad from left stick", () => {
    const bindings = defaultBindings();
    expect(resolveAction(bindings, "KeyW")).toBe("lsUp");
    expect(resolveRemoteAction(bindings, "KeyW")).toBe("key.Up");
    expect(resolveRemoteAction(bindings, "KeyA")).toBe("key.Left");
    expect(resolveRemoteAction(bindings, "KeyS")).toBe("key.Down");
    expect(resolveRemoteAction(bindings, "KeyD")).toBe("key.Right");
    expect(resolveRemoteAction(bindings, "ArrowUp")).toBe("key.Up");
    expect(resolveRemoteAction(bindings, "Space")).toBe("key.A");
    expect(resolveRemoteAction(bindings, "KeyN")).toBe("key.Nexus");
    // Streaming-only actions do not map to remote InjectKey commands.
    expect(resolveRemoteAction(bindings, "ShiftLeft")).toBeNull();
    expect(resolveRemoteAction(bindings, "Semicolon")).toBeNull();
    expect(resolveRemoteAction(bindings, "BracketLeft")).toBeNull();
    expect(resolveRemoteAction(bindings, "KeyI")).toBeNull();
    expect(resolveRemoteAction(bindings, "F8")).toBeNull();
  });

  it("formats readable labels", () => {
    expect(formatKeyCode("KeyW")).toBe("W");
    expect(formatKeyCode("ShiftLeft")).toBe("Left Shift");
    expect(formatKeyCode("Semicolon")).toBe(";");
    expect(formatKeyCode("BracketLeft")).toBe("[");
    expect(formatKeyCode("ArrowUp")).toBe("↑");
    expect(formatKeyCode("Space")).toBe("Space");
    expect(formatKeyCode(null)).toBe("Unbound");
    expect(formatShortKeyCode("ShiftLeft")).toBe("LShift");
    expect(formatShortKeyCode("KeyW")).toBe("W");
    expect(formatShortKeyCode(null)).toBe("");
  });
});
