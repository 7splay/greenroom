import { describe, expect, it } from "vitest";
import { marketLabel, STORE_MARKETS } from "./markets";

describe("STORE_MARKETS", () => {
  it("contains unique uppercase two-letter market codes", () => {
    const codes = STORE_MARKETS.map((m) => m.code);
    expect(new Set(codes).size).toBe(codes.length);
    for (const code of codes) {
      expect(code).toMatch(/^[A-Z]{2}$/);
    }
  });

  it("formats known and unknown market codes cleanly", () => {
    expect(marketLabel("us")).toBe("United States (US)");
    expect(marketLabel("DE")).toBe("Germany (DE)");
    expect(marketLabel("xx")).toBe("XX");
  });
});
