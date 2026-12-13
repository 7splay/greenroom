import { describe, expect, it } from "vitest";
import type { Game, InstalledApp } from "./api";
import {
  DEFAULT_QUERY,
  DEFAULT_SOURCES,
  filterGames,
  gameFromInstalled,
  isFiltered,
  mergeInstalledGames,
  mergeLibrary,
  normalizeSources,
  sourceCount,
  summarize,
  toggleSource,
} from "./games";

function game(id: string, name: string, extra: Partial<Game> = {}): Game {
  return {
    titleId: id,
    name,
    isGame: true,
    cover: null,
    square: null,
    hero: null,
    logo: null,
    platforms: ["PC"],
    isGamePass: false,
    lastPlayed: null,
    achievements: { current: 0, total: 10, currentGamerscore: 0, totalGamerscore: 100 },
    hasAchievements: true,
    progress: 0,
    completion: "notStarted",
    productId: null,
    ...extra,
  };
}

const library = [
  game("1", "Halo", {
    lastPlayed: "2026-12-01T00:00:00Z",
    progress: 1,
    completion: "completed",
    platforms: ["Xbox Series"],
    achievements: { current: 10, total: 10, currentGamerscore: 100, totalGamerscore: 100 },
    productId: "9HALO",
  }),
  game("2", "Cuphead", {
    lastPlayed: "2026-11-01T00:00:00Z",
    isGamePass: true,
    progress: 0.5,
    completion: "inProgress",
  }),
  game("3", "Asteroids", { lastPlayed: "2026-12-05T00:00:00Z" }),
  game("4", "Settings App", { isGame: false, hasAchievements: false, completion: "none" }),
];
const playtime = { "1": 600, "2": 6000 };

describe("filterGames", () => {
  it("sorts by last played and hides apps by default", () => {
    expect(filterGames(library, DEFAULT_QUERY, playtime).map((g) => g.titleId)).toEqual(["3", "1", "2"]);
  });
  it("sorts by time played with unknown playtime last", () => {
    const sorted = filterGames(library, { ...DEFAULT_QUERY, sort: "timePlayed" }, playtime);
    expect(sorted.map((g) => g.titleId)).toEqual(["2", "1", "3"]);
  });
  it("filters by platform, status and search", () => {
    expect(
      filterGames(library, { ...DEFAULT_QUERY, platform: "Xbox Series" }, {}).map((g) => g.name),
    ).toEqual(["Halo"]);
    expect(filterGames(library, { ...DEFAULT_QUERY, status: "inProgress" }, {}).map((g) => g.name)).toEqual([
      "Cuphead",
    ]);
    expect(filterGames(library, { ...DEFAULT_QUERY, search: "AST" }, {}).map((g) => g.name)).toEqual([
      "Asteroids",
    ]);
    expect(filterGames(library, DEFAULT_QUERY, {}).some((g) => !g.isGame)).toBe(false);
  });
});

describe("library sources", () => {
  it("toggles independently and refuses to clear the last source", () => {
    const next = toggleSource(DEFAULT_SOURCES, "installed");
    expect(next).toEqual({ ...DEFAULT_SOURCES, installed: true });
    expect(toggleSource({ ...DEFAULT_SOURCES, played: false, installed: true }, "installed")).toEqual({
      ...DEFAULT_SOURCES,
      played: false,
      installed: true,
    });
    expect(sourceCount(DEFAULT_SOURCES)).toBe(1);
  });

  it("keeps Game Pass tiers mutually exclusive (one of Essential, Premium, Ultimate)", () => {
    const withEssential = toggleSource(DEFAULT_SOURCES, "gamePassEssential");
    expect(withEssential.played).toBe(true);
    expect(withEssential.gamePassEssential).toBe(true);

    const switched = toggleSource(withEssential, "gamePassUltimate");
    expect(switched.played).toBe(true);
    expect(switched.gamePassEssential).toBe(false);
    expect(switched.gamePassPremium).toBe(false);
    expect(switched.gamePassUltimate).toBe(true);

    const cleared = toggleSource(switched, "gamePassUltimate");
    expect(cleared).toEqual(DEFAULT_SOURCES);

    expect(
      normalizeSources({
        played: false,
        installed: false,
        gamePassEssential: true,
        gamePassPremium: true,
        gamePassUltimate: true,
      }),
    ).toEqual({
      played: false,
      installed: false,
      gamePassEssential: false,
      gamePassPremium: false,
      gamePassUltimate: true,
    });
  });

  it("intersects selected sources with AND and prefers played stats", () => {
    const essential = [
      game("9", "Only Essential", { productId: "9E", isGamePass: true, hasAchievements: false }),
      game("1", "Halo", { productId: "9HALO", isGamePass: true, hasAchievements: false }),
    ];
    const installed = [
      game("1", "Halo", { productId: "9HALO", lastPlayed: "2026-12-11T00:00:00Z", hasAchievements: false }),
      game("99", "Only Installed", { productId: "9ONLY", hasAchievements: false }),
    ];
    const merged = mergeLibrary(
      {
        played: true,
        installed: true,
        gamePassEssential: true,
        gamePassPremium: false,
        gamePassUltimate: false,
      },
      {
        played: library,
        installed,
        essential,
        premium: [],
        ultimate: [],
      },
    );
    // Halo is the only title present in played AND installed AND essential.
    expect(merged.map((g) => g.name)).toEqual(["Halo"]);
    expect(merged[0]?.hasAchievements).toBe(true);
    expect(merged[0]?.lastPlayed).toBe("2026-12-11T00:00:00Z");
    expect(merged[0]?.isGamePass).toBe(true);
  });

  it("matches played history to Game Pass by title id or catalog product id", () => {
    const played = [game("ABCD", "Halo", { hasAchievements: true, productId: null })];
    const essential = [
      game("ABCD", "Halo", {
        productId: "9HALO",
        isGamePass: true,
        hasAchievements: false,
        cover: "https://x/c",
      }),
    ];
    const merged = mergeLibrary(
      {
        played: true,
        installed: false,
        gamePassEssential: true,
        gamePassPremium: false,
        gamePassUltimate: false,
      },
      { played, installed: [], essential, premium: [], ultimate: [] },
      { essential: ["9HALO", "9OTHER"] },
    );
    expect(merged).toHaveLength(1);
    expect(merged[0]?.productId).toBe("9HALO");
    expect(merged[0]?.hasAchievements).toBe(true);
    expect(merged[0]?.cover).toBe("https://x/c");
  });

  it("matches played rows to Game Pass from SIGLS ids before products are hydrated", () => {
    const played = [game("1", "Halo", { productId: "9HALO", hasAchievements: true })];
    const merged = mergeLibrary(
      {
        played: true,
        installed: false,
        gamePassEssential: true,
        gamePassPremium: false,
        gamePassUltimate: false,
      },
      { played, installed: [], essential: [], premium: [], ultimate: [] },
      { essential: ["9HALO", "9OTHER"] },
    );
    expect(merged).toHaveLength(1);
    expect(merged[0]?.name).toBe("Halo");
    expect(merged[0]?.isGamePass).toBe(true);
  });
});

describe("installed merge", () => {
  it("enriches installed apps from the played library and keeps product ids", () => {
    const apps: InstalledApp[] = [
      {
        productId: "9HALO",
        titleId: "1",
        name: "Halo",
        isGame: true,
        sizeBytes: 1e9,
        lastActive: "2026-12-10T00:00:00Z",
        instanceId: "a#b",
      },
      {
        productId: "9ONLY",
        titleId: "99",
        name: "Only Installed",
        isGame: true,
        sizeBytes: 2e9,
        lastActive: null,
        instanceId: "c#d",
      },
      {
        productId: "9SPOT",
        titleId: null,
        name: "Spotify",
        isGame: false,
        sizeBytes: 1,
        lastActive: null,
        instanceId: "e#f",
      },
    ];
    const merged = mergeInstalledGames(apps, library);
    expect(merged.map((g) => g.name)).toEqual(["Halo", "Only Installed"]);
    expect(merged[0]?.productId).toBe("9HALO");
    // Keeps titlehub's lastPlayed rather than overwriting with xccs lastActive.
    expect(merged[0]?.lastPlayed).toBe("2026-12-01T00:00:00Z");
    expect(gameFromInstalled(apps[2]!, library)).toBeNull();
  });
});

describe("summaries", () => {
  it("adds gamerscore and playtime", () => {
    expect(summarize(library, playtime)).toEqual({ count: 4, gamerscore: 100, minutes: 6600 });
    expect(isFiltered(DEFAULT_QUERY)).toBe(false);
    expect(isFiltered({ ...DEFAULT_QUERY, search: "x" })).toBe(true);
    expect(isFiltered({ ...DEFAULT_QUERY, sources: { ...DEFAULT_SOURCES, installed: true } })).toBe(true);
  });
});
