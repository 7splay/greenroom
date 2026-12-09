import { describe, expect, it } from "vitest";
import { GAMES_ART_PRELOAD, warmImages, warmedImages } from "./images";

describe("warmImages", () => {
  it("exposes a first-screen preload size", () => {
    expect(GAMES_ART_PRELOAD).toBe(60);
  });

  it("no-ops when every url is already warm or missing", async () => {
    warmedImages.add("https://example.invalid/a.png");
    await expect(
      warmImages([null, "https://example.invalid/a.png", undefined], { timeoutMs: 50 }),
    ).resolves.toBeUndefined();
  });
});
