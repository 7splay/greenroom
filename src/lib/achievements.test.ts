import { describe, expect, it } from "vitest";
import type { Achievement } from "./api";
import { arrangeAchievements, progressText, rarityLabel } from "./achievements";

function ach(id: string, extra: Partial<Achievement> = {}): Achievement {
  return {
    id,
    name: id,
    description: null,
    lockedDescription: null,
    unlocked: false,
    isSecret: false,
    gamerscore: 10,
    unlockDate: null,
    icon: null,
    rarity: null,
    progressCurrent: null,
    progressTarget: null,
    ...extra,
  };
}

const list = [
  ach("a", { gamerscore: 5, rarity: { category: "Common", percentage: 60 } }),
  ach("b", {
    unlocked: true,
    unlockDate: "2026-01-01T00:00:00Z",
    rarity: { category: "Rare", percentage: 4.2 },
  }),
  ach("c", { gamerscore: 50 }),
  ach("d", {
    unlocked: true,
    unlockDate: "2026-06-01T00:00:00Z",
    rarity: { category: "Common", percentage: 30 },
  }),
];
const ids = (l: Achievement[]) => l.map((a) => a.id).join("");

describe("arrangeAchievements", () => {
  it("puts recent unlocks first, then locked in game order", () => {
    expect(ids(arrangeAchievements(list, "all", "default"))).toBe("dbac");
  });
  it("filters by state", () => {
    expect(ids(arrangeAchievements(list, "locked", "default"))).toBe("ac");
    expect(ids(arrangeAchievements(list, "unlocked", "default"))).toBe("db");
  });
  it("sorts by rarity and gamerscore", () => {
    expect(ids(arrangeAchievements(list, "all", "rarity"))).toBe("bdac");
    expect(ids(arrangeAchievements(list, "all", "gamerscore"))).toBe("cbda");
  });
});

describe("labels", () => {
  it("formats rarity and progress", () => {
    expect(rarityLabel(list[1]!)).toBe("Rare · 4%");
    expect(rarityLabel(ach("x", { rarity: { category: "Rare", percentage: 0.42 } }))).toBe("Rare · 0.4%");
    expect(rarityLabel(list[0]!)).toBe("60%");
    expect(progressText(ach("p", { progressCurrent: "3", progressTarget: "10" }))).toBe("3/10");
    expect(progressText(ach("p", { progressCurrent: "0", progressTarget: "1" }))).toBeNull();
  });
});
