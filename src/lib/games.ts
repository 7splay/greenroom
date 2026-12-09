import type { Game } from "./api";

export type GameSort = "lastPlayed" | "timePlayed" | "name" | "completion" | "achievements";
export type StatusFilter = "all" | "completed" | "inProgress" | "notStarted";
export const PLATFORMS = ["Xbox Series", "Xbox One", "Xbox 360", "PC", "Mobile"] as const;

export type GameQuery = {
  search: string;
  sort: GameSort;
  platform: string; // "all" or one of PLATFORMS
  status: StatusFilter;
  onlyAchievements: boolean;
  onlyGamePass: boolean;
  includeApps: boolean;
};

export const DEFAULT_QUERY: GameQuery = {
  search: "",
  sort: "lastPlayed",
  platform: "all",
  status: "all",
  onlyAchievements: false,
  onlyGamePass: false,
  includeApps: false,
};

const time = (iso: string | null) => (iso ? new Date(iso).getTime() || 0 : 0);
const byName = (a: Game, b: Game) => a.name.localeCompare(b.name, "en", { sensitivity: "base" });

export function filterGames(games: Game[], query: GameQuery, playtime: Record<string, number>): Game[] {
  const needle = query.search.trim().toLowerCase();
  const list = games.filter(
    (g) =>
      (query.includeApps || g.isGame) &&
      (!needle || g.name.toLowerCase().includes(needle)) &&
      (query.platform === "all" || g.platforms.includes(query.platform)) &&
      (query.status === "all" || g.completion === query.status) &&
      (!query.onlyAchievements || g.hasAchievements) &&
      (!query.onlyGamePass || g.isGamePass === true),
  );
  const minutes = (g: Game) => playtime[g.titleId] ?? -1;
  const compare: Record<GameSort, (a: Game, b: Game) => number> = {
    lastPlayed: (a, b) => time(b.lastPlayed) - time(a.lastPlayed) || byName(a, b),
    timePlayed: (a, b) => minutes(b) - minutes(a) || byName(a, b),
    name: byName,
    completion: (a, b) =>
      Number(b.hasAchievements) - Number(a.hasAchievements) || b.progress - a.progress || byName(a, b),
    achievements: (a, b) =>
      b.achievements.current - a.achievements.current ||
      b.achievements.currentGamerscore - a.achievements.currentGamerscore ||
      byName(a, b),
  };
  return list.sort(compare[query.sort]);
}

export function isFiltered(query: GameQuery): boolean {
  return (
    query.search.trim() !== "" ||
    query.platform !== "all" ||
    query.status !== "all" ||
    query.onlyAchievements ||
    query.onlyGamePass ||
    query.includeApps
  );
}

export function summarize(games: Game[], playtime: Record<string, number>) {
  return {
    count: games.length,
    gamerscore: games.reduce((sum, g) => sum + g.achievements.currentGamerscore, 0),
    minutes: games.reduce((sum, g) => sum + (playtime[g.titleId] ?? 0), 0),
  };
}
