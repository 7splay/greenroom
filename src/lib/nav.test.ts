import { describe, expect, it, vi } from "vitest";
import { moveFocus, pickNext, type Box } from "./nav";

const box = (left: number, top: number, width = 100, height = 100): Box => ({ left, top, width, height });

describe("pickNext", () => {
  const grid = [box(0, 0), box(120, 0), box(240, 0), box(0, 120), box(120, 120), box(240, 120)];

  it("moves along a row and column", () => {
    const from = grid[1]!;
    const others = grid.filter((b) => b !== from);
    expect(others[pickNext(from, others, "right")]).toBe(grid[2]);
    expect(others[pickNext(from, others, "left")]).toBe(grid[0]);
    expect(others[pickNext(from, others, "down")]).toBe(grid[4]);
    expect(pickNext(from, others, "up")).toBe(-1);
  });

  it("prefers aligned targets over closer diagonal ones", () => {
    const from = box(0, 0);
    const candidates = [box(110, 90), box(300, 0)];
    expect(pickNext(from, candidates, "right")).toBe(1);
  });
});

it("starts at the preferred control, but not while it is disabled", () => {
  const control = (preferred: boolean) => ({
    focus: vi.fn(),
    hasAttribute: () => preferred,
    getBoundingClientRect: () => box(0, 0),
  });
  const [signIn, quit] = [control(true), control(false)];
  vi.stubGlobal("document", { querySelectorAll: () => [], activeElement: null });
  vi.stubGlobal("getComputedStyle", () => ({ visibility: "visible" }));
  const page = (enabled: unknown[]) =>
    ({ querySelectorAll: () => enabled, querySelector: () => signIn }) as unknown as ParentNode;
  expect(moveFocus("down", page([quit, signIn]))).toBe(true);
  expect(signIn.focus).toHaveBeenCalledTimes(1);
  expect(moveFocus("down", page([quit]))).toBe(true);
  expect(quit.focus).toHaveBeenCalledTimes(1);
  vi.unstubAllGlobals();
});
