import type { Game, InstalledApp } from "./api";

export type GameSort = "dateAdded" | "lastPlayed" | "timePlayed" | "name" | "completion" | "achievements";
export type StatusFilter = "all" | "hasData" | "noData" | "completed" | "inProgress" | "notStarted";
/** Game Pass subscription tiers; each is its own independent filter chip. */
export type GamePassTier = "essential" | "premium" | "ultimate";
export type GamePassBadge = GamePassTier | "gamePass";
/** What to browse in a tier: all of it, or one of Xbox's own short lists. */
export type PassList = "all" | "added" | "leaving";
/** Milliseconds since 1970 for each lowercase product id; null when Xbox gives no date. */
export type PassDates = Record<string, number | null>;
export type StoreFilter = "gamesAndDlc" | "games" | "all" | "addons";
export type StorePlatform = "xbox" | "Xbox Series" | "Xbox One" | "PC" | "all";

export const PLATFORMS = ["Xbox Series", "Xbox One", "Xbox 360", "PC", "Mobile"] as const;

/** Independent library sources. Combinations use AND (intersection), not OR. */
export type LibrarySources = {
  played: boolean;
  installed: boolean;
  gamePassEssential: boolean;
  gamePassPremium: boolean;
  gamePassUltimate: boolean;
};

export type GameQuery = {
  search: string;
  sort: GameSort;
  platform: string; // "all" or one of PLATFORMS
  status: StatusFilter;
  reverse: boolean;
  excludeLowerTiers: boolean;
  passList: PassList;
  sources: LibrarySources;
};

export const DEFAULT_SOURCES: LibrarySources = {
  played: true,
  installed: false,
  gamePassEssential: false,
  gamePassPremium: false,
  gamePassUltimate: false,
};

export const DEFAULT_QUERY: GameQuery = {
  search: "",
  sort: "lastPlayed",
  platform: "all",
  status: "all",
  reverse: false,
  excludeLowerTiers: false,
  passList: "all",
  sources: { ...DEFAULT_SOURCES },
};

export const SOURCE_CHIPS: Array<{ key: keyof LibrarySources; label: string }> = [
  { key: "played", label: "Played" },
  { key: "installed", label: "Installed" },
  { key: "gamePassEssential", label: "Game Pass Essential" },
  { key: "gamePassPremium", label: "Game Pass Premium" },
  { key: "gamePassUltimate", label: "Game Pass Ultimate" },
];

export const PASS_LISTS: Array<{ key: PassList; label: string }> = [
  { key: "all", label: "All" },
  { key: "added", label: "Recently added" },
  { key: "leaving", label: "Leaving soon" },
];

const time = (iso: string | null) => (iso ? new Date(iso).getTime() || 0 : 0);
const byName = (a: Game, b: Game) => a.name.localeCompare(b.name, "en", { sensitivity: "base" });

export function matchingGames(games: Game[], query: GameQuery): Game[] {
  const needle = query.search.trim().toLowerCase();
  return games.filter(
    (g) =>
      g.isGame &&
      (!needle || g.name.toLowerCase().includes(needle)) &&
      (query.platform === "all" || g.platforms.includes(query.platform)) &&
      (query.status === "all" ||
        (query.status === "hasData" && g.hasAchievements) ||
        (query.status === "noData" && !g.hasAchievements) ||
        // Game Pass products absent from title history have no achievement summary.
        (query.status === "notStarted" &&
          g.isGamePass === true &&
          g.completion === "none" &&
          !g.lastPlayed &&
          !g.hasAchievements) ||
        g.completion === query.status),
  );
}

export function compareEntryDates(
  a: number | null | undefined,
  b: number | null | undefined,
  reverse: boolean,
) {
  if (a == null || b == null) return Number(a == null) - Number(b == null);
  return reverse ? a - b : b - a;
}

/** The products of a tier on a short list: newest first, or the first to leave first. */
export function onPassList(ids: string[], list: "added" | "leaving", dates: PassDates): string[] {
  const key = (id: string) => id.trim().toLowerCase();
  return ids
    .filter((id) => Object.hasOwn(dates, key(id)))
    .sort((a, b) => compareEntryDates(dates[key(a)], dates[key(b)], list === "leaving"));
}

/** Longer ago, the year says more than the day. */
const RECENT_MS = 330 * 86_400_000;

/** When a game came to Game Pass, or its last day there. The date itself stays on one line. */
export function passDateLabel(
  date: number | null | undefined,
  list: PassList,
  now = Date.now(),
): string | undefined {
  if (!date) return list === "leaving" ? undefined : "Date unknown";
  const text = (options: Intl.DateTimeFormatOptions) =>
    new Date(date).toLocaleDateString("en-US", { month: "short", ...options }).replaceAll(" ", "\u00a0");
  // A game leaves at one moment everywhere, so its last day depends on where you are.
  if (list === "leaving") return `Leaves ${text({ day: "numeric" })}`;
  const recent = now - date < RECENT_MS;
  return `Added ${text({ timeZone: "UTC", ...(recent ? { day: "numeric" } : { year: "numeric" }) })}`;
}

export function indexTitleDates(dates: PassDates, catalogTitles: Record<string, string>, ids: string[]) {
  const index = new Map<string, number>();
  for (const id of ids) {
    const key = id.trim().toLowerCase();
    const title = catalogTitles[key]?.trim().toLowerCase();
    const date = dates[key];
    if (title && date != null) index.set(title, Math.min(index.get(title) ?? date, date));
  }
  return index;
}

export function entryDate(game: Game, dates: PassDates, titleDates?: ReadonlyMap<string, number>) {
  return (
    dates[game.productId?.trim().toLowerCase() ?? ""] ?? titleDates?.get(game.titleId.trim().toLowerCase())
  );
}

export function filterGames(
  games: Game[],
  query: GameQuery,
  playtime: Record<string, number>,
  dates: PassDates = {},
  titleDates?: ReadonlyMap<string, number>,
): Game[] {
  const added = (game: Game) => entryDate(game, dates, titleDates);
  const list = matchingGames(games, query);
  const minutes = (g: Game) => playtime[g.titleId] ?? -1;
  const direction = query.reverse ? -1 : 1;
  // Keep missing values at the end in either direction.
  const numeric = (a: number, b: number) => Number(a < 0) - Number(b < 0) || direction * (b - a);
  const played = (game: Game) => time(game.lastPlayed) || -1;
  const compare: Record<GameSort, (a: Game, b: Game) => number> = {
    dateAdded: (a, b) => compareEntryDates(added(a), added(b), query.reverse) || byName(a, b),
    lastPlayed: (a, b) => numeric(played(a), played(b)) || byName(a, b),
    timePlayed: (a, b) => numeric(minutes(a), minutes(b)) || byName(a, b),
    name: (a, b) => direction * byName(a, b),
    completion: (a, b) =>
      numeric(a.hasAchievements ? a.progress : -1, b.hasAchievements ? b.progress : -1) || byName(a, b),
    achievements: (a, b) =>
      numeric(
        a.hasAchievements ? a.achievements.current : -1,
        b.hasAchievements ? b.achievements.current : -1,
      ) ||
      direction * (b.achievements.currentGamerscore - a.achievements.currentGamerscore) ||
      byName(a, b),
  };
  return list.sort(compare[query.sort]);
}

/** True when any non-default source or secondary filter is active. */
export function isFiltered(query: GameQuery): boolean {
  const sources = query.sources;
  const sourcesChanged =
    !sources.played ||
    sources.installed ||
    sources.gamePassEssential ||
    sources.gamePassPremium ||
    sources.gamePassUltimate;
  return query.search.trim() !== "" || query.platform !== "all" || query.status !== "all" || sourcesChanged;
}

export function sourceCount(sources: LibrarySources): number {
  return SOURCE_CHIPS.reduce((n, { key }) => n + (sources[key] ? 1 : 0), 0);
}

const GAME_PASS_KEYS: ReadonlyArray<keyof LibrarySources> = [
  "gamePassEssential",
  "gamePassPremium",
  "gamePassUltimate",
];

/** Ensures at most one Game Pass tier is active (higher tiers include lower) and >= 1 source is on. */
export function normalizeSources(sources: LibrarySources): LibrarySources {
  const next = { ...sources };
  if (next.gamePassUltimate) {
    next.gamePassPremium = false;
    next.gamePassEssential = false;
  } else if (next.gamePassPremium) {
    next.gamePassEssential = false;
  }
  return sourceCount(next) === 0 ? { ...DEFAULT_SOURCES } : next;
}

/**
 * Toggle one library source.
 * Game Pass tiers are mutually exclusive (switching tiers replaces the previous one).
 * Clearing the last source switches between the library and the full Game Pass catalog.
 */
export function toggleSource(sources: LibrarySources, key: keyof LibrarySources): LibrarySources {
  const isTier = GAME_PASS_KEYS.includes(key);
  const next = { ...sources };
  if (isTier) {
    const turningOn = !sources[key];
    for (const tierKey of GAME_PASS_KEYS) next[tierKey] = false;
    if (turningOn) next[key] = true;
  } else {
    next[key] = !sources[key];
  }
  if (sourceCount(next) === 0) next[isTier ? "played" : "gamePassUltimate"] = true;
  return next;
}

/** Sample without replacement, so a second pick can skip the previous title. */
export function shuffled<T>(items: readonly T[]): T[] {
  const result = [...items];
  for (let i = result.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    [result[i], result[j]] = [result[j]!, result[i]!];
  }
  return result;
}

export function isGamePick(game: Game): boolean {
  return game.isGame && (!game.storeKind || game.storeKind === "game");
}

export function summarize(games: Game[], playtime: Record<string, number>) {
  return {
    count: games.length,
    gamerscore: games.reduce((sum, g) => sum + g.achievements.currentGamerscore, 0),
    minutes: games.reduce((sum, g) => sum + (playtime[g.titleId] ?? 0), 0),
  };
}

const EMPTY_ACHIEVEMENTS = {
  current: 0,
  total: 0,
  currentGamerscore: 0,
  totalGamerscore: 0,
};

function newerDate(a: string | null, b: string | null): string | null {
  if (!a) return b;
  if (!b) return a;
  return time(b) > time(a) ? b : a;
}

/** Prefer the candidate that already has play/achievement data when merging sources. */
function preferGame(a: Game, b: Game): Game {
  const score = (g: Game) =>
    Number(g.hasAchievements) * 4 +
    Number(!!g.lastPlayed) * 2 +
    Number(!!(g.cover || g.square)) +
    Number(!!g.productId);
  const better = score(b) > score(a) ? b : a;
  const other = better === a ? b : a;
  return {
    ...better,
    productId: better.productId ?? other.productId,
    lastPlayed: newerDate(better.lastPlayed, other.lastPlayed),
    isGamePass:
      better.isGamePass === true || other.isGamePass === true
        ? true
        : (better.isGamePass ?? other.isGamePass),
    cover: better.cover ?? other.cover,
    square: better.square ?? other.square,
    hero: better.hero ?? other.hero,
    logo: better.logo ?? other.logo,
  };
}

type LibraryBucket = {
  games: Game[];
  /** Full Game Pass SIGLS product ids when known — membership uses these, not only hydrated rows. */
  productIds?: string[];
};

function dedupeGames(games: Game[]): Game[] {
  const byTitle = new Map<string, Game>();
  const byProduct = new Map<string, Game>();
  for (const game of games) {
    if (!game.isGame) continue;
    const titleKey = game.titleId.toLowerCase();
    const productKey = game.productId?.trim().toLowerCase() || "";
    const existing = (productKey ? byProduct.get(productKey) : undefined) ?? byTitle.get(titleKey);
    const merged = existing ? preferGame(existing, game) : game;
    if (existing && existing.titleId.toLowerCase() !== merged.titleId.toLowerCase()) {
      byTitle.delete(existing.titleId.toLowerCase());
    }
    if (existing?.productId) {
      const oldProduct = existing.productId.trim().toLowerCase();
      if (oldProduct && oldProduct !== productKey) byProduct.delete(oldProduct);
    }
    byTitle.set(merged.titleId.toLowerCase(), merged);
    const product = merged.productId?.trim().toLowerCase();
    if (product) byProduct.set(product, merged);
  }
  return [...byTitle.values()];
}

function catalogKeys(games: Game[], productIds?: string[]): Set<string> {
  const keys = new Set<string>();
  for (const game of games) {
    if (!game.isGame) continue;
    keys.add(`t:${game.titleId.toLowerCase()}`);
    const product = game.productId?.trim().toLowerCase();
    if (product) keys.add(`p:${product}`);
  }
  for (const id of productIds ?? []) {
    const product = id.trim().toLowerCase();
    if (product) keys.add(`p:${product}`);
  }
  return keys;
}

function gameKeys(game: Game): string[] {
  const keys = [`t:${game.titleId.toLowerCase()}`];
  const product = game.productId?.trim().toLowerCase();
  if (product) keys.push(`p:${product}`);
  return keys;
}

function inCatalog(game: Game, keys: Set<string>): boolean {
  return gameKeys(game).some((key) => keys.has(key));
}

function findMatch(game: Game, list: Game[]): Game | undefined {
  const title = game.titleId.toLowerCase();
  const product = game.productId?.trim().toLowerCase();
  return list.find((other) => {
    if (!other.isGame) return false;
    if (other.titleId.toLowerCase() === title) return true;
    const otherProduct = other.productId?.trim().toLowerCase();
    return !!product && !!otherProduct && product === otherProduct;
  });
}

/**
 * Intersection (AND) of every selected library source.
 * A game must match each selected chip. Game Pass membership uses SIGLS product ids when
 * loaded, so Played ∩ Game Pass works before every catalog row is hydrated; title-id matches
 * appear as product details load for history rows that lack a product id.
 */
export function mergeLibrary(
  sources: LibrarySources,
  buckets: {
    played: Game[];
    installed: Game[];
    essential: Game[];
    premium: Game[];
    ultimate: Game[];
  },
  catalogIds: {
    essential?: string[];
    premium?: string[];
    ultimate?: string[];
  } = {},
): Game[] {
  const selected: LibraryBucket[] = [];
  if (sources.played) selected.push({ games: buckets.played });
  if (sources.installed) selected.push({ games: buckets.installed });
  if (sources.gamePassEssential) {
    selected.push({ games: buckets.essential, productIds: catalogIds.essential });
  }
  if (sources.gamePassPremium) {
    selected.push({ games: buckets.premium, productIds: catalogIds.premium });
  }
  if (sources.gamePassUltimate) {
    selected.push({ games: buckets.ultimate, productIds: catalogIds.ultimate });
  }
  if (!selected.length) return [];

  let result = dedupeGames(selected[0]!.games);
  for (let i = 1; i < selected.length; i++) {
    const bucket = selected[i]!;
    const keys = catalogKeys(bucket.games, bucket.productIds);
    // Empty key set (tier still loading) → nothing can match yet.
    if (!keys.size) return [];
    result = result
      .filter((game) => inCatalog(game, keys))
      .map((game) => {
        const match = findMatch(game, bucket.games);
        if (match) return preferGame(game, match);
        // Matched a Game Pass id before that product was hydrated.
        if (bucket.productIds?.length) return { ...game, isGamePass: true };
        return game;
      });
  }
  return result;
}

/**
 * Builds a library row for a console-installed title, preferring art and stats from title history
 * when the same game is already known.
 */
export function gameFromInstalled(item: InstalledApp, library: Game[]): Game | null {
  if (!item.isGame) return null;
  const byId = item.titleId ? library.find((g) => g.titleId === item.titleId) : undefined;
  const byProduct = item.productId ? library.find((g) => g.productId === item.productId) : undefined;
  const byName = library.find((g) => g.name.localeCompare(item.name, "en", { sensitivity: "base" }) === 0);
  const known = byId ?? byProduct ?? byName;
  if (known) {
    return {
      ...known,
      productId: known.productId ?? item.productId,
      // Use titlehub's lastTimePlayed; xccs installedApps.lastActiveTime is often a stale sentinel (~2019).
      lastPlayed: known.lastPlayed,
    };
  }
  const titleId = item.titleId?.trim() || item.productId?.trim();
  if (!titleId) return null;
  return {
    titleId,
    name: item.name,
    isGame: true,
    cover: null,
    square: null,
    hero: null,
    logo: null,
    platforms: [],
    isGamePass: null,
    lastPlayed: null,
    achievements: EMPTY_ACHIEVEMENTS,
    hasAchievements: false,
    progress: 0,
    completion: "none",
    productId: item.productId,
  };
}

/** Dedupes installed rows across consoles (same title or product id). */
export function mergeInstalledGames(apps: InstalledApp[], library: Game[]): Game[] {
  return mergeLibrary(
    {
      played: false,
      installed: true,
      gamePassEssential: false,
      gamePassPremium: false,
      gamePassUltimate: false,
    },
    {
      played: [],
      installed: apps.map((item) => gameFromInstalled(item, library)).filter((g): g is Game => g != null),
      essential: [],
      premium: [],
      ultimate: [],
    },
  );
}

/**
 * With AND filters the visible library is the intersection; "available" is that count.
 * Optional pending Game Pass ids are ignored here — membership already uses full SIGLS ids.
 */
export function availableLibraryCount(loaded: Game[], _pendingIds: string[] = []): number {
  return loaded.length;
}

export function tierFromSource(key: keyof LibrarySources): GamePassTier | null {
  switch (key) {
    case "gamePassEssential":
      return "essential";
    case "gamePassPremium":
      return "premium";
    case "gamePassUltimate":
      return "ultimate";
    default:
      return null;
  }
}

export function isNumericTitleId(id: string): boolean {
  return /^\d+$/.test(id.trim());
}

/**
 * Enriches Microsoft Store search hits with play history (numeric XboxTitleId for playtime,
 * achievements, lastPlayed, and fallback art) while keeping the Store result's productId and
 * high-resolution hydrated Display Catalog artwork.
 */
export function enrichStoreResults(results: Game[], played: Game[]): Game[] {
  const out: Array<{ game: Game; direct: boolean }> = [];
  const indexByTitle = new Map<string, number>();

  // Index once per result set instead of scanning the full account history for each game.
  const titles = new Map<string, Game>();
  const products = new Map<string, Game>();
  for (const game of played) {
    if (!game.isGame) continue;
    const title = game.titleId.trim().toLowerCase();
    const product = game.productId?.trim().toLowerCase();
    if (!titles.has(title)) titles.set(title, game);
    if (product && !products.has(product)) products.set(product, game);
  }
  for (const hit of results) {
    if (!hit.isGame) continue;
    const byTitle = titles.get(hit.titleId.trim().toLowerCase());
    const byProduct = products.get(hit.productId?.trim().toLowerCase() ?? "");
    // Only fall back to exact name matching when the Store SKU lacks a numeric XboxTitleId
    // (e.g. bundles like Halo MCC whose Display Catalog AlternateIds omit XboxTitleId).
    const byName =
      !byTitle && !byProduct && !isNumericTitleId(hit.titleId)
        ? played.find((g) => g.isGame && g.name.localeCompare(hit.name, "en", { sensitivity: "base" }) === 0)
        : undefined;
    const known = byTitle ?? byProduct ?? byName;
    const direct = !!(byTitle || byProduct);

    const hydrated = !!hit.hero;
    const merged: Game = known
      ? {
          ...known,
          name: hit.name,
          productId: hit.productId ?? known.productId,
          isGamePass:
            known.isGamePass === true || hit.isGamePass === true
              ? true
              : (known.isGamePass ?? hit.isGamePass),
          cover: hydrated ? (hit.cover ?? known.cover) : (known.cover ?? hit.cover),
          square: hydrated ? (hit.square ?? known.square) : (known.square ?? hit.square),
          hero: hit.hero ?? known.hero,
          logo: hydrated ? (hit.logo ?? known.logo) : (known.logo ?? hit.logo),
          platforms: [...new Set([...known.platforms, ...hit.platforms])],
          storePrice: hit.storePrice ?? known.storePrice,
          storeKind: hit.storeKind ?? known.storeKind,
          consoleInstallBytes: hit.consoleInstallBytes,
          consoleDownloadBytes: hit.consoleDownloadBytes,
        }
      : hit;

    const key = merged.titleId.trim().toLowerCase();
    const existingIndex = indexByTitle.get(key);
    if (existingIndex === undefined) {
      indexByTitle.set(key, out.length);
      out.push({ game: merged, direct });
    } else if (direct && !out[existingIndex]!.direct) {
      out[existingIndex] = { game: merged, direct };
    }
  }

  return out.map((entry) => entry.game);
}

/** Filters Microsoft Store search results by item category and platform. */
export function filterStoreGames(
  games: Game[],
  filter: StoreFilter,
  platform: StorePlatform = "xbox",
): Game[] {
  const byKind = (() => {
    switch (filter) {
      case "all":
        return games;
      case "games":
        return games.filter((g) => !g.storeKind || g.storeKind === "game");
      case "gamesAndDlc":
        return games.filter((g) => g.storeKind !== "consumable");
      case "addons":
        return games.filter((g) => g.storeKind === "dlc" || g.storeKind === "consumable");
    }
  })();
  if (platform === "all") return byKind;
  if (platform === "xbox") {
    return byKind.filter((g) => !g.platforms.length || g.platforms.some((p) => p.startsWith("Xbox")));
  }
  return byKind.filter((g) => g.platforms.includes(platform));
}

type TierIndex = { ids: string[]; loaded: boolean; failed: boolean; loading: boolean };

// Compare complete product indexes, even when only one page of cover art has loaded.
export function tierDifference(tier: "premium" | "ultimate", catalogs: Record<GamePassTier, TierIndex>) {
  const gamePassUltimate = tier === "ultimate";
  const { essential, premium, ultimate } = catalogs;
  const selected = gamePassUltimate ? ultimate : premium;
  const lower = gamePassUltimate ? [essential, premium] : [essential];
  const required = [selected, ...lower];
  if (required.some((t) => !t.loaded)) {
    return {
      status: required.some((t) => !t.loaded && t.failed && !t.loading)
        ? ("failed" as const)
        : ("loading" as const),
      ids: [],
      products: new Set<string>(),
    };
  }
  const key = (id: string) => id.trim().toLowerCase();
  const excluded = new Set(lower.flatMap((t) => t.ids.map(key)));
  const products = new Set<string>();
  const ids = selected.ids.filter((id) => {
    const product = key(id);
    if (!product || excluded.has(product) || products.has(product)) return false;
    products.add(product);
    return true;
  });
  return { status: "ready" as const, ids, products };
}

export type GamePassTierSets = {
  essential: ReadonlySet<string>;
  premium: ReadonlySet<string>;
  ultimate: ReadonlySet<string>;
};

/** Lowest Game Pass tier that includes `game`, or `"gamePass"` fallback when tier lists lack its id. */
export function lowestGamePassTier(game: Game, sets: GamePassTierSets): GamePassBadge | null {
  const pid = game.productId?.trim().toLowerCase();
  if (pid) {
    if (sets.essential.has(pid)) return "essential";
    if (sets.premium.has(pid)) return "premium";
    if (sets.ultimate.has(pid)) return "ultimate";
  }
  return game.isGamePass ? "gamePass" : null;
}

export function gamePassBadgeLabel(badge: GamePassBadge): string {
  switch (badge) {
    case "essential":
      return "Essential";
    case "premium":
      return "Premium";
    case "ultimate":
      return "Ultimate";
    case "gamePass":
      return "Game Pass";
  }
}

export function gamePassFullLabel(badge: GamePassBadge): string {
  switch (badge) {
    case "essential":
      return "Game Pass Essential";
    case "premium":
      return "Game Pass Premium";
    case "ultimate":
      return "Game Pass Ultimate";
    case "gamePass":
      return "Game Pass";
  }
}
