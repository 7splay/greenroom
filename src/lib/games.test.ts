import { describe, expect, it } from "vitest";
import type { Game, InstalledApp } from "./api";
import {
  DEFAULT_QUERY,
  DEFAULT_SOURCES,
  enrichStoreResults,
  entryDate,
  indexTitleDates,
  filterGames,
  filterStoreGames,
  gameFromInstalled,
  gamePassBadgeLabel,
  gamePassFullLabel,
  isFiltered,
  lowestGamePassTier,
  mergeInstalledGames,
  mergeLibrary,
  normalizeSources,
  onPassList,
  passDateLabel,
  sourceCount,
  summarize,
  toggleSource,
  type PassList,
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
  it("reverses the chosen sort while keeping missing playtime last", () => {
    const query = { ...DEFAULT_QUERY, reverse: true };
    expect(filterGames(library, { ...query, sort: "timePlayed" }, playtime).map((g) => g.titleId)).toEqual([
      "1",
      "2",
      "3",
    ]);
    expect(filterGames(library, { ...query, sort: "name" }, playtime).map((g) => g.titleId)).toEqual([
      "1",
      "2",
      "3",
    ]);
    expect(filterGames(library, query, playtime).map((g) => g.titleId)).toEqual(["2", "1", "3"]);
  });
  it("distinguishes missing achievement data from zero unlocks", () => {
    const unknown = game("5", "Unknown", { hasAchievements: false, completion: "none" });
    const rows = [...library, unknown];
    expect(filterGames(rows, { ...DEFAULT_QUERY, status: "noData" }, {})).toEqual([unknown]);
    expect(filterGames(rows, { ...DEFAULT_QUERY, status: "hasData" }, {})).toEqual(
      filterGames(library, DEFAULT_QUERY, {}),
    );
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
  it("switches between Ultimate and Played only when clearing the last source", () => {
    const next = toggleSource(DEFAULT_SOURCES, "installed");
    expect(next).toEqual({ ...DEFAULT_SOURCES, installed: true });
    const installed = toggleSource(next, "played");
    expect(installed).toEqual({ ...DEFAULT_SOURCES, played: false, installed: true });
    const ultimate = { ...DEFAULT_SOURCES, played: false, gamePassUltimate: true };
    expect(toggleSource(installed, "installed")).toEqual(ultimate);
    expect(toggleSource(DEFAULT_SOURCES, "played")).toEqual(ultimate);
    for (const tier of ["gamePassEssential", "gamePassPremium", "gamePassUltimate"] as const) {
      expect(toggleSource({ ...DEFAULT_SOURCES, played: false, [tier]: true }, tier)).toEqual(
        DEFAULT_SOURCES,
      );
    }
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

describe("enrichStoreResults", () => {
  it("merges played history by titleId, productId, or name fallback and dedupes SKUs", () => {
    const played = [
      game("2043073184", "Halo Infinite", {
        productId: "9PP5G1F0C2B6",
        hasAchievements: true,
        achievements: { current: 20, total: 100, currentGamerscore: 250, totalGamerscore: 1000 },
        lastPlayed: "2026-12-10T00:00:00Z",
        cover: "https://example.invalid/played-cover.png",
        hero: "https://example.invalid/played-hero.png",
      }),
      game("1144039928", "Halo: The Master Chief Collection", {
        hasAchievements: true,
        lastPlayed: "2026-11-01T00:00:00Z",
      }),
    ];
    const results = [
      // Campaign SKU without XboxTitleId (matches by name fallback)
      game("9NP1P1WFS0LB", "Halo Infinite", {
        productId: "9NP1P1WFS0LB",
        cover: "https://example.invalid/campaign-poster.png",
        hero: "https://example.invalid/campaign-hero.png",
      }),
      // Base SKU with XboxTitleId (direct match — should win dedupe over Campaign name match)
      game("2043073184", "Halo Infinite", {
        productId: "9PP5G1F0C2B6",
        cover: "https://example.invalid/base-poster.png",
        hero: "https://example.invalid/base-hero.png",
      }),
      // MCC bundle without XboxTitleId (matches played MCC by name fallback)
      game("9MT8PTGVHX2P", "Halo: The Master Chief Collection", {
        productId: "9MT8PTGVHX2P",
        cover: "https://example.invalid/mcc-poster.png",
        hero: "https://example.invalid/mcc-hero.png",
      }),
      // Distinct remake with a different numeric XboxTitleId must NOT merge by name
      game("999999", "Halo Infinite", {
        productId: "9NREMAKE",
        hasAchievements: false,
        cover: "https://example.invalid/remake-poster.png",
        hero: "https://example.invalid/remake-hero.png",
      }),
    ];

    const enriched = enrichStoreResults(results, played);
    expect(enriched).toHaveLength(3);
    expect(enriched[0]?.titleId).toBe("2043073184");
    expect(enriched[0]?.productId).toBe("9PP5G1F0C2B6");
    expect(enriched[0]?.hasAchievements).toBe(true);
    expect(enriched[0]?.lastPlayed).toBe("2026-12-10T00:00:00Z");
    expect(enriched[0]?.cover).toBe("https://example.invalid/base-poster.png");
    expect(enriched[1]?.titleId).toBe("1144039928");
    expect(enriched[1]?.productId).toBe("9MT8PTGVHX2P");
    expect(enriched[1]?.lastPlayed).toBe("2026-11-01T00:00:00Z");
    expect(enriched[2]?.titleId).toBe("999999");
    expect(enriched[2]?.hasAchievements).toBe(false);
  });
});

describe("filterStoreGames", () => {
  const hits = [
    game("1", "THE FINALS", { storeKind: "game", platforms: ["Xbox Series"] }),
    game("2", "Phantom Liberty", { storeKind: "dlc", platforms: ["Xbox Series"] }),
    game("3", "THE FINALS +2400 Coins", { storeKind: "consumable", platforms: ["Xbox Series"] }),
    game("4", "Minecraft", { storeKind: "game", platforms: ["Xbox Series", "Xbox One", "PC"] }),
    game("5", "GTA V Enhanced (PC)", { storeKind: "game", platforms: ["PC"] }),
  ];

  it("filters by games, gamesAndDlc, addons, and all", () => {
    expect(filterStoreGames(hits, "games", "all").map((g) => g.titleId)).toEqual(["1", "4", "5"]);
    expect(filterStoreGames(hits, "gamesAndDlc", "all").map((g) => g.titleId)).toEqual(["1", "2", "4", "5"]);
    expect(filterStoreGames(hits, "addons", "all").map((g) => g.titleId)).toEqual(["2", "3"]);
    expect(filterStoreGames(hits, "all", "all").map((g) => g.titleId)).toEqual(["1", "2", "3", "4", "5"]);
  });

  it("filters by store platform (defaults to Xbox consoles, excluding PC-only)", () => {
    expect(filterStoreGames(hits, "games").map((g) => g.titleId)).toEqual(["1", "4"]);
    expect(filterStoreGames(hits, "games", "Xbox Series").map((g) => g.titleId)).toEqual(["1", "4"]);
    expect(filterStoreGames(hits, "games", "Xbox One").map((g) => g.titleId)).toEqual(["4"]);
    expect(filterStoreGames(hits, "games", "PC").map((g) => g.titleId)).toEqual(["4", "5"]);
  });
});

describe("lowestGamePassTier", () => {
  const sets = {
    essential: new Set(["9ess"]),
    premium: new Set(["9ess", "9prem"]),
    ultimate: new Set(["9ess", "9prem", "9ult"]),
  };

  it("returns the lowest subscription tier containing the game", () => {
    expect(lowestGamePassTier(game("1", "A", { productId: "9ESS" }), sets)).toBe("essential");
    expect(lowestGamePassTier(game("2", "B", { productId: "9PREM" }), sets)).toBe("premium");
    expect(lowestGamePassTier(game("3", "C", { productId: "9ULT" }), sets)).toBe("ultimate");
    expect(lowestGamePassTier(game("4", "D", { productId: "9NONE", isGamePass: true }), sets)).toBe(
      "gamePass",
    );
    expect(lowestGamePassTier(game("5", "E", { productId: "9NONE", isGamePass: false }), sets)).toBeNull();
    expect(gamePassBadgeLabel("essential")).toBe("Essential");
    expect(gamePassBadgeLabel("premium")).toBe("Premium");
    expect(gamePassBadgeLabel("ultimate")).toBe("Ultimate");
    expect(gamePassBadgeLabel("gamePass")).toBe("Game Pass");
    expect(gamePassFullLabel("essential")).toBe("Game Pass Essential");
    expect(gamePassFullLabel("premium")).toBe("Game Pass Premium");
    expect(gamePassFullLabel("ultimate")).toBe("Game Pass Ultimate");
  });
});

describe("entryDate", () => {
  it("uses the matched catalog edition when the history product id differs", () => {
    const row = game("title-1", "Halo", { productId: "HISTORY" });
    const index = indexTitleDates({ catalog: 100, other: 10 }, { catalog: "title-1", other: "title-1" }, [
      "CATALOG",
    ]);
    expect(entryDate(row, { catalog: 100 }, index)).toBe(100);
    expect(entryDate(row, { history: 50 }, index)).toBe(50);
  });
});

describe("short Game Pass lists", () => {
  it("keeps the products of the tier in the order of their dates", () => {
    const dates = { old: 1, mid: 2, new: 3, undated: null, elsewhere: 9 };
    const ids = ["UNDATED", "OLD", " new ", "Mid", "NOT-LISTED"];
    expect(onPassList(ids, "added", dates)).toEqual([" new ", "Mid", "OLD", "UNDATED"]);
    expect(onPassList(ids, "leaving", dates)).toEqual(["OLD", "Mid", " new ", "UNDATED"]);
    expect(onPassList(ids, "added", {})).toEqual([]);
  });

  it("says when a game arrived or leaves", () => {
    const label = (date: number | null, list: PassList) =>
      passDateLabel(date, list, Date.UTC(2027, 0, 5))?.replaceAll("\u00a0", " ");
    // An arrival is the same day everywhere.
    expect(label(Date.UTC(2026, 11, 17, 23, 30), "added")).toBe("Added Dec 17");
    expect(label(Date.UTC(2026, 2, 1), "all")).toBe("Added Mar 1");
    expect(label(Date.UTC(2026, 0, 1), "all")).toBe("Added Jan 2026");
    expect(label(Date.UTC(2019, 11, 31, 23, 30), "all")).toBe("Added Dec 2019");
    expect(label(new Date(2027, 0, 15, 2).getTime(), "leaving")).toBe("Leaves Jan 15");
    expect(label(null, "added")).toBe("Date unknown");
    expect(label(null, "leaving")).toBeUndefined();
  });

  it("keeps the date on one line in narrow tiles", () => {
    expect(passDateLabel(Date.UTC(2026, 11, 17), "added", Date.UTC(2026, 11, 29))).toBe("Added Dec\u00a017");
  });
});
