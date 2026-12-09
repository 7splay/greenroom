import { describe, expect, it } from "vitest";
import { pickNext, type Box } from "./nav";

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
