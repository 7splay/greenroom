import { describe, expect, it } from "vitest";
import type { Game } from "./api";
import { DEFAULT_QUERY, filterGames, isFiltered, summarize } from "./games";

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
  it("filters by platform, status, Game Pass and search", () => {
    expect(
      filterGames(library, { ...DEFAULT_QUERY, platform: "Xbox Series" }, {}).map((g) => g.name),
    ).toEqual(["Halo"]);
    expect(filterGames(library, { ...DEFAULT_QUERY, status: "inProgress" }, {}).map((g) => g.name)).toEqual([
      "Cuphead",
    ]);
    expect(filterGames(library, { ...DEFAULT_QUERY, onlyGamePass: true }, {}).length).toBe(1);
    expect(filterGames(library, { ...DEFAULT_QUERY, search: "AST" }, {}).map((g) => g.name)).toEqual([
      "Asteroids",
    ]);
    expect(filterGames(library, { ...DEFAULT_QUERY, includeApps: true, sort: "name" }, {}).length).toBe(4);
  });
  it("sorts by completion and achievements", () => {
    expect(filterGames(library, { ...DEFAULT_QUERY, sort: "completion" }, {})[0]?.name).toBe("Halo");
    expect(filterGames(library, { ...DEFAULT_QUERY, sort: "achievements" }, {})[0]?.name).toBe("Halo");
  });
});

describe("summaries", () => {
  it("adds gamerscore and playtime", () => {
    expect(summarize(library, playtime)).toEqual({ count: 4, gamerscore: 100, minutes: 6600 });
    expect(isFiltered(DEFAULT_QUERY)).toBe(false);
    expect(isFiltered({ ...DEFAULT_QUERY, search: "x" })).toBe(true);
  });
});
