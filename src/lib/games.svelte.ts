import { SvelteMap } from "svelte/reactivity";
import { api, errorText, type Game, type InstalledApp } from "./api";
import {
  availableLibraryCount,
  DEFAULT_QUERY,
  DEFAULT_SOURCES,
  enrichStoreResults,
  isGamePick,
  matchingGames,
  shuffled,
  isNumericTitleId,
  lowestGamePassTier,
  mergeInstalledGames,
  mergeLibrary,
  normalizeSources,
  toggleSource,
  type GamePassBadge,
  type GamePassTier,
  type GameQuery,
  type LibrarySources,
  type StoreFilter,
  type StorePlatform,
} from "./games";
import { GAMES_ART_PRELOAD, warmImages } from "./images";
import { type PendingInstall } from "./remote";
import { app } from "./state.svelte";

const QUERY_KEY = "greenroom.games.query";
const LAYOUT_KEY = "greenroom.games.layout";
const STORE_FILTER_KEY = "greenroom.games.storeFilter";
const STORE_PLATFORM_KEY = "greenroom.games.storePlatform";
/** How many Game Pass products to hydrate per page (Display Catalog). */
export const GAME_PASS_PAGE = 40;

function savedStoreFilter(): StoreFilter {
  const raw = globalThis.localStorage?.getItem(STORE_FILTER_KEY);
  return raw === "games" || raw === "gamesAndDlc" || raw === "all" || raw === "addons" ? raw : "gamesAndDlc";
}

function savedStorePlatform(): StorePlatform {
  const raw = globalThis.localStorage?.getItem(STORE_PLATFORM_KEY);
  return raw === "xbox" || raw === "Xbox Series" || raw === "Xbox One" || raw === "PC" || raw === "all"
    ? raw
    : "xbox";
}

type TierState = {
  ids: string[];
  items: Game[];
  /** Index into `ids` for the next hydrate page. */
  next: number;
  loading: boolean;
  hydrating: boolean;
  loaded: boolean;
  failed: boolean;
};

function emptyTier(): TierState {
  return { ids: [], items: [], next: 0, loading: false, hydrating: false, loaded: false, failed: false };
}

function savedQuery(): GameQuery {
  try {
    const saved = JSON.parse(globalThis.localStorage?.getItem(QUERY_KEY) ?? "{}") as Partial<GameQuery> & {
      onlyGamePass?: boolean;
      onlyAchievements?: boolean;
      library?: string;
    };
    const { onlyGamePass, onlyAchievements, library, sources: savedSources, ...rest } = saved;
    if (onlyAchievements && (!rest.status || rest.status === "all")) rest.status = "hasData";
    let sources: LibrarySources = { ...DEFAULT_SOURCES, ...(savedSources ?? {}) };
    if (!savedSources) {
      if (library === "installed") sources = { ...DEFAULT_SOURCES, played: false, installed: true };
      else if (library === "gamePass" || onlyGamePass) {
        sources = { ...DEFAULT_SOURCES, played: false, gamePassUltimate: true };
      }
    }
    return { ...DEFAULT_QUERY, ...rest, sources: normalizeSources(sources), search: "" };
  } catch {
    return { ...DEFAULT_QUERY };
  }
}

class GameStore {
  items = $state<Game[]>([]);
  // Keep sent installs across detail page visits, scoped to this sign-in.
  pendingInstalls = new SvelteMap<string, PendingInstall>();
  installedApps = $state<InstalledApp[]>([]);
  playtime = $state<Record<string, number>>({});
  loading = $state(false);
  loaded = $state(false);
  failed = $state(false);
  installedLoading = $state(false);
  installedLoaded = $state(false);
  installedFailed = $state(false);
  essentialState = $state<TierState>(emptyTier());
  premiumState = $state<TierState>(emptyTier());
  ultimateState = $state<TierState>(emptyTier());
  playtimeLoading = $state(false);
  /** Microsoft Store search hits (any Xbox game with a product id for install). */
  storeResults = $state<Game[]>([]);
  storeLoading = $state(false);
  storeFailed = $state(false);
  storeQuery = $state("");
  storeFilter = $state<StoreFilter>(savedStoreFilter());
  storePlatform = $state<StorePlatform>(savedStorePlatform());
  query = $state<GameQuery>(savedQuery());
  layout = $state<"grid" | "list">(globalThis.localStorage?.getItem(LAYOUT_KEY) === "list" ? "list" : "grid");
  openId = $state<string | null>(null);
  private epoch = 0;
  private catalogEpoch = 0;
  private playtimeRun = 0;
  private playtimeRequested = new Set<string>();
  private storeRun = 0;
  private pendingOpen: { titleId: string | null; name: string } | null = null;

  constructor() {
    app.onSignOut(() => {
      this.epoch++;
      this.catalogEpoch++;
      this.items = [];
      this.installedApps = [];
      this.pendingInstalls = new SvelteMap();
      this.playtime = {};
      this.playtimeRequested.clear();
      this.loaded = false;
      this.loading = false;
      this.failed = false;
      this.installedLoading = false;
      this.installedLoaded = false;
      this.installedFailed = false;
      this.essentialState = emptyTier();
      this.premiumState = emptyTier();
      this.ultimateState = emptyTier();
      this.playtimeLoading = false;
      this.storeResults = [];
      this.storeLoading = false;
      this.storeFailed = false;
      this.storeQuery = "";
      this.openId = null;
    });
  }

  get searchingStore(): boolean {
    return this.query.search.trim().length > 0;
  }

  /** Drops cached Game Pass lists and Store search hits (e.g. after changing Store region). */
  resetCatalog() {
    this.catalogEpoch++;
    this.storeRun++;
    this.essentialState = emptyTier();
    this.premiumState = emptyTier();
    this.ultimateState = emptyTier();
    this.storeResults = [];
    this.storeLoading = false;
    this.storeFailed = false;
    this.storeQuery = "";
  }

  private tierState(tier: GamePassTier): TierState {
    switch (tier) {
      case "essential":
        return this.essentialState;
      case "premium":
        return this.premiumState;
      case "ultimate":
        return this.ultimateState;
    }
  }

  private setTierState(tier: GamePassTier, next: TierState) {
    switch (tier) {
      case "essential":
        this.essentialState = next;
        break;
      case "premium":
        this.premiumState = next;
        break;
      case "ultimate":
        this.ultimateState = next;
        break;
    }
  }

  get installed(): Game[] {
    return mergeInstalledGames(this.installedApps, this.items);
  }
  /** Store search hits reactively enriched with played history (playtime, achievements, lastPlayed). */
  get storeItems(): Game[] {
    return enrichStoreResults(this.storeResults, this.items);
  }
  /** Normalized productId sets per Game Pass tier for lowest-tier badge lookup. */
  get tierIdSets() {
    return {
      essential: new Set(this.essentialState.ids.map((id) => id.trim().toLowerCase())),
      premium: new Set(this.premiumState.ids.map((id) => id.trim().toLowerCase())),
      ultimate: new Set(this.ultimateState.ids.map((id) => id.trim().toLowerCase())),
    };
  }

  gamePassTier(game: Game): GamePassBadge | null {
    return lowestGamePassTier(game, this.tierIdSets);
  }

  setStoreFilter(filter: StoreFilter) {
    this.storeFilter = filter;
    globalThis.localStorage?.setItem(STORE_FILTER_KEY, filter);
  }

  setStorePlatform(platform: StorePlatform) {
    this.storePlatform = platform;
    globalThis.localStorage?.setItem(STORE_PLATFORM_KEY, platform);
  }

  /** Silently fetches SIGLS product id lists for all 3 tiers so badges show the lowest tier. */
  ensureTierIndex() {
    for (const tier of ["essential", "premium", "ultimate"] as const) {
      const state = this.tierState(tier);
      if (state.loaded || state.loading) continue;
      const epoch = this.catalogEpoch;
      this.setTierState(tier, { ...state, loading: true });
      api
        .gamePassIds(tier)
        .then((ids) => {
          if (epoch !== this.catalogEpoch) return;
          const latest = this.tierState(tier);
          this.setTierState(tier, {
            ...latest,
            ids,
            loading: false,
            loaded: true,
            failed: false,
          });
          if (this.gamePassOnly && latest.next === 0 && ids.length > 0 && !latest.hydrating) {
            const s = this.query.sources;
            const selected =
              (tier === "essential" && s.gamePassEssential) ||
              (tier === "premium" && s.gamePassPremium) ||
              (tier === "ultimate" && s.gamePassUltimate);
            if (selected) void this.hydrateTier(tier, GAME_PASS_PAGE);
          }
        })
        .catch((error) => {
          if (epoch !== this.catalogEpoch) return;
          const latest = this.tierState(tier);
          this.setTierState(tier, { ...latest, loading: false });
          void api.log(`gamepass tier index ${tier} unavailable: ${errorText(error)}`);
        });
    }
  }

  get essential(): Game[] {
    return this.essentialState.items;
  }
  get premium(): Game[] {
    return this.premiumState.items;
  }
  get ultimate(): Game[] {
    return this.ultimateState.items;
  }

  /** Intersection (AND) of every currently selected source. */
  get libraryItems(): Game[] {
    const s = this.query.sources;
    return mergeLibrary(
      this.query.sources,
      {
        played: this.items,
        installed: this.installed,
        essential: this.essentialState.items,
        premium: this.premiumState.items,
        ultimate: this.ultimateState.items,
      },
      {
        essential: s.gamePassEssential && this.essentialState.loaded ? this.essentialState.ids : undefined,
        premium: s.gamePassPremium && this.premiumState.loaded ? this.premiumState.ids : undefined,
        ultimate: s.gamePassUltimate && this.ultimateState.loaded ? this.ultimateState.ids : undefined,
      },
    );
  }

  private get activeTierIds(): readonly string[] {
    const s = this.query.sources;
    if (s.gamePassEssential) return this.essentialState.ids;
    if (s.gamePassPremium) return this.premiumState.ids;
    if (s.gamePassUltimate) return this.ultimateState.ids;
    return [];
  }

  /** Sample the full tier without advancing the user's browsing position. */
  async pickTierGame(previous: string | null, cancelled: () => boolean): Promise<Game | undefined> {
    const epoch = this.catalogEpoch;
    const ids = shuffled(this.activeTierIds);
    const known = new SvelteMap(this.libraryItems.map((game) => [game.productId, game]));
    let fallback: Game | undefined;
    while (ids.length) {
      const batch = ids.splice(0, 20);
      const missing = batch.filter((id) => !known.has(id));
      if (missing.length) {
        for (const game of await api.gamePassProducts(missing)) known.set(game.productId, game);
      }
      if (cancelled() || epoch !== this.catalogEpoch) return;
      const batchGames = batch.flatMap((id) => known.get(id) ?? []);
      const matches = matchingGames(batchGames, this.query).filter(isGamePick);
      fallback ??= matches[0];
      const pick = matches.find((game) => game.titleId !== previous);
      if (pick) return pick;
    }
    return fallback;
  }

  /** Size of the active library (total SIGLS count when browsing a Game Pass tier alone). */
  get availableCount(): number {
    if (this.gamePassOnly) return Math.max(this.libraryItems.length, this.activeTierIds.length);
    return availableLibraryCount(this.libraryItems);
  }

  sourceCount(key: keyof LibrarySources): number | null {
    switch (key) {
      case "played":
        return this.loaded ? this.items.filter((g) => g.isGame).length : null;
      case "installed":
        return this.installedLoaded ? this.installed.length : null;
      case "gamePassEssential":
        return this.essentialState.loaded ? this.essentialState.ids.length : null;
      case "gamePassPremium":
        return this.premiumState.loaded ? this.premiumState.ids.length : null;
      case "gamePassUltimate":
        return this.ultimateState.loaded ? this.ultimateState.ids.length : null;
    }
  }

  get catalogLoading(): boolean {
    const s = this.query.sources;
    return (
      (s.played && this.loading && !this.loaded) ||
      (s.installed && this.installedLoading && !this.installedLoaded) ||
      (s.gamePassEssential && this.essentialState.loading && !this.essentialState.loaded) ||
      (s.gamePassPremium && this.premiumState.loading && !this.premiumState.loaded) ||
      (s.gamePassUltimate && this.ultimateState.loading && !this.ultimateState.loaded)
    );
  }

  get catalogFailed(): boolean {
    const s = this.query.sources;
    return (
      (s.played && this.failed && !this.loaded) ||
      (s.installed && this.installedFailed && !this.installedLoaded) ||
      (s.gamePassEssential && this.essentialState.failed && !this.essentialState.loaded) ||
      (s.gamePassPremium && this.premiumState.failed && !this.premiumState.loaded) ||
      (s.gamePassUltimate && this.ultimateState.failed && !this.ultimateState.loaded)
    );
  }

  get catalogReady(): boolean {
    const s = this.query.sources;
    if (s.played && !this.loaded) return false;
    if (s.installed && !this.installedLoaded) return false;
    if (s.gamePassEssential && !this.essentialState.loaded) return false;
    if (s.gamePassPremium && !this.premiumState.loaded) return false;
    if (s.gamePassUltimate && !this.ultimateState.loaded) return false;
    return true;
  }

  get gamePassHydrating(): boolean {
    const s = this.query.sources;
    return (
      (s.gamePassEssential && this.essentialState.hydrating) ||
      (s.gamePassPremium && this.premiumState.hydrating) ||
      (s.gamePassUltimate && this.ultimateState.hydrating)
    );
  }

  /** At least one Game Pass tier chip is on. */
  get gamePassSelected(): boolean {
    const s = this.query.sources;
    return s.gamePassEssential || s.gamePassPremium || s.gamePassUltimate;
  }

  /**
   * True when browsing a Game Pass tier on its own (no Played / Installed AND filter).
   * When Played or Installed is also selected, membership uses SIGLS productIds directly —
   * we never need to hydrate all 900+ Display Catalog products.
   */
  get gamePassOnly(): boolean {
    const s = this.query.sources;
    return this.gamePassSelected && !s.played && !s.installed;
  }

  /**
   * True when browsing Game Pass alone and the active tier still has product ids left to hydrate.
   */
  get hasMoreGamePass(): boolean {
    if (!this.gamePassOnly) return false;
    const s = this.query.sources;
    return (
      (s.gamePassEssential && this.essentialState.next < this.essentialState.ids.length) ||
      (s.gamePassPremium && this.premiumState.next < this.premiumState.ids.length) ||
      (s.gamePassUltimate && this.ultimateState.next < this.ultimateState.ids.length)
    );
  }

  saveQuery() {
    const { search: _search, ...rest } = this.query;
    globalThis.localStorage?.setItem(QUERY_KEY, JSON.stringify(rest));
  }

  setLayout(layout: "grid" | "list") {
    this.layout = layout;
    globalThis.localStorage?.setItem(LAYOUT_KEY, layout);
  }

  toggleSource(key: keyof LibrarySources) {
    const sources = toggleSource(this.query.sources, key);
    this.query = { ...this.query, sources };
    this.saveQuery();
    void this.ensureSources();
  }

  async refresh() {
    if (this.loading) return;
    const epoch = this.epoch;
    this.loading = true;
    this.failed = false;
    try {
      const games = await api.listGames();
      if (epoch !== this.epoch) return;
      await warmImages(
        games.map((g) => (this.layout === "list" ? g.square : (g.cover ?? g.square))),
        { limit: GAMES_ART_PRELOAD },
      );
      if (epoch !== this.epoch) return;
      this.items = games;
      this.loaded = true;
      if (!games.length) app.notify("No games returned.");
      this.resolvePendingOpen();
      void this.loadPlaytime(games);
      // Only refresh catalogs the user still has selected — never pull Game Pass while on Played alone.
      const s = this.query.sources;
      if (s.installed && this.installedLoaded) void this.refreshInstalled();
      if (s.gamePassEssential && this.essentialState.loaded) void this.refreshTier("essential");
      if (s.gamePassPremium && this.premiumState.loaded) void this.refreshTier("premium");
      if (s.gamePassUltimate && this.ultimateState.loaded) void this.refreshTier("ultimate");
    } catch (error) {
      if (epoch === this.epoch) {
        this.failed = true;
        app.fail(error);
        this.pendingOpen = null;
      }
    } finally {
      if (epoch === this.epoch) this.loading = false;
    }
  }

  async refreshTier(tier: GamePassTier) {
    const current = this.tierState(tier);
    if (current.loading) return;
    const epoch = this.catalogEpoch;
    this.setTierState(tier, { ...emptyTier(), loading: true });
    try {
      const ids = await api.gamePassIds(tier);
      if (epoch !== this.catalogEpoch) return;
      this.setTierState(tier, {
        ids,
        items: [],
        next: 0,
        loading: false,
        hydrating: false,
        loaded: true,
        failed: false,
      });
      // Only hydrate Display Catalog rows when browsing Game Pass on its own.
      // When combined with Played/Installed (AND), SIGLS productIds are enough for instant matching.
      if (this.gamePassOnly) {
        await this.hydrateTier(tier, GAME_PASS_PAGE);
      }
    } catch (error) {
      if (epoch === this.catalogEpoch) {
        this.setTierState(tier, { ...emptyTier(), failed: true });
        app.fail(error);
      }
    }
  }

  async hydrateTier(tier: GamePassTier, count = GAME_PASS_PAGE): Promise<number> {
    const state = this.tierState(tier);
    if (!state.loaded || state.hydrating || state.next >= state.ids.length) return 0;
    const epoch = this.catalogEpoch;
    const slice = state.ids.slice(state.next, state.next + count);
    if (!slice.length) return 0;
    this.setTierState(tier, { ...state, hydrating: true });
    try {
      const games = await api.gamePassProducts(slice);
      if (epoch !== this.catalogEpoch) return 0;
      await warmImages(
        games.map((g) => (this.layout === "list" ? g.square : (g.cover ?? g.square))),
        { limit: GAMES_ART_PRELOAD },
      );
      if (epoch !== this.catalogEpoch) return 0;
      const latest = this.tierState(tier);
      const known = new Set(
        latest.items.flatMap((g) =>
          [g.productId?.trim().toLowerCase(), g.titleId.toLowerCase()].filter((id): id is string => !!id),
        ),
      );
      const added = games.filter((g) => {
        const product = g.productId?.trim().toLowerCase();
        const title = g.titleId.toLowerCase();
        return !((product && known.has(product)) || known.has(title));
      });
      this.setTierState(tier, {
        ...latest,
        items: [...latest.items, ...added],
        next: latest.next + slice.length,
        hydrating: false,
      });
      return added.length;
    } catch (error) {
      if (epoch === this.catalogEpoch) app.fail(error);
      return 0;
    } finally {
      const latest = this.tierState(tier);
      if (latest.hydrating) {
        this.setTierState(tier, {
          ...latest,
          next: epoch === this.catalogEpoch ? Math.max(latest.next, state.next + slice.length) : latest.next,
          hydrating: false,
        });
      }
    }
  }

  /** Hydrate the next page of the active Game Pass tier when browsing Game Pass alone. */
  async loadMoreGamePass(): Promise<number> {
    if (!this.gamePassOnly) return 0;
    const before = this.libraryItems.length;
    let guard = 0;
    while (this.hasMoreGamePass && guard < 10) {
      guard += 1;
      const s = this.query.sources;
      const jobs: Array<Promise<number>> = [];
      if (s.gamePassEssential) jobs.push(this.hydrateTier("essential"));
      if (s.gamePassPremium) jobs.push(this.hydrateTier("premium"));
      if (s.gamePassUltimate) jobs.push(this.hydrateTier("ultimate"));
      if (!jobs.length) break;
      await Promise.all(jobs);
      if (this.libraryItems.length > before) break;
    }
    return this.libraryItems.length - before;
  }

  async refreshInstalled() {
    if (this.installedLoading) return;
    // Title history provides cover art, playtime, and real lastPlayed for installed games.
    this.ensurePlayed();
    const epoch = this.epoch;
    this.installedLoading = true;
    this.installedFailed = false;
    try {
      const consoles = await api.listConsoles();
      if (epoch !== this.epoch) return;
      const lists = await Promise.all(
        consoles
          .filter((c) => c.remoteManagementEnabled)
          .map(async (target) => {
            try {
              return await api.installedApps(target.id);
            } catch (error) {
              void api.log(`installed games unavailable console=${target.id}: ${errorText(error)}`);
              return [] as InstalledApp[];
            }
          }),
      );
      if (epoch !== this.epoch) return;
      this.installedApps = lists.flat();
      await warmImages(
        this.installed.map((g) => (this.layout === "list" ? g.square : (g.cover ?? g.square))),
        { limit: GAMES_ART_PRELOAD },
      );
      if (epoch !== this.epoch) return;
      this.installedLoaded = true;
    } catch (error) {
      if (epoch === this.epoch) {
        this.installedFailed = true;
        app.fail(error);
      }
    } finally {
      if (epoch === this.epoch) this.installedLoading = false;
    }
  }

  private async loadPlaytime(games: Game[]) {
    const run = ++this.playtimeRun;
    const epoch = this.epoch;
    const current = () => run === this.playtimeRun && epoch === this.epoch;
    const ids = games.map((g) => g.titleId).filter(isNumericTitleId);
    for (const id of ids) this.playtimeRequested.add(id);
    this.playtimeLoading = true;
    try {
      const minutes = await api.playtime(ids);
      if (current()) this.playtime = { ...this.playtime, ...minutes };
    } catch (error) {
      void api.log(`playtime unavailable: ${errorText(error)}`);
    } finally {
      if (current()) this.playtimeLoading = false;
    }
  }

  /** Fetches playtime for numeric XboxTitleIds (e.g. from Store search) not yet queried. */
  private async loadMissingPlaytime(games: Game[]) {
    const epoch = this.epoch;
    const missing = games
      .map((g) => g.titleId)
      .filter((id) => isNumericTitleId(id) && !(id in this.playtime) && !this.playtimeRequested.has(id));
    if (!missing.length) return;
    for (const id of missing) this.playtimeRequested.add(id);
    try {
      const minutes = await api.playtime(missing);
      if (epoch === this.epoch && Object.keys(minutes).length) {
        this.playtime = { ...this.playtime, ...minutes };
      }
    } catch (error) {
      void api.log(`search playtime unavailable: ${errorText(error)}`);
    }
  }

  ensure() {
    void this.ensureSources();
    this.ensureTierIndex();
  }

  /** Ensures title history is loaded (for cover art and real lastPlayed in Installed / Remote views). */
  ensurePlayed() {
    if (!this.loaded && !this.loading) void this.refresh();
  }

  ensureSources() {
    const s = this.query.sources;
    if (s.played && !this.loaded && !this.loading) void this.refresh();
    if (s.installed && !this.installedLoaded && !this.installedLoading) void this.refreshInstalled();
    const ensureTier = (on: boolean, tier: GamePassTier, state: TierState) => {
      if (!on) return;
      if (!state.loaded && !state.loading) void this.refreshTier(tier);
      else if (
        this.gamePassOnly &&
        state.loaded &&
        state.next === 0 &&
        state.ids.length > 0 &&
        !state.hydrating
      ) {
        void this.hydrateTier(tier, GAME_PASS_PAGE);
      }
    };
    ensureTier(s.gamePassEssential, "essential", this.essentialState);
    ensureTier(s.gamePassPremium, "premium", this.premiumState);
    ensureTier(s.gamePassUltimate, "ultimate", this.ultimateState);
  }

  retrySelected() {
    const s = this.query.sources;
    if (s.played) void this.refresh();
    if (s.installed) void this.refreshInstalled();
    if (s.gamePassEssential) void this.refreshTier("essential");
    if (s.gamePassPremium) void this.refreshTier("premium");
    if (s.gamePassUltimate) void this.refreshTier("ultimate");
  }

  /** Debounced Microsoft Store search. Empty query clears store results. */
  scheduleStoreSearch(raw: string) {
    const needle = raw.trim();
    const run = ++this.storeRun;
    if (!needle) {
      this.storeResults = [];
      this.storeQuery = "";
      this.storeLoading = false;
      this.storeFailed = false;
      return;
    }
    this.storeLoading = true;
    this.storeFailed = false;
    globalThis.setTimeout(() => {
      if (run !== this.storeRun) return;
      void this.runStoreSearch(needle, run);
    }, 280);
  }

  private async runStoreSearch(needle: string, run: number) {
    const epoch = this.epoch;
    // Load title history so searched games inherit playtime, achievements, and lastPlayed.
    this.ensurePlayed();
    this.ensureTierIndex();
    try {
      const hits = await api.searchStore(needle);
      if (run !== this.storeRun || epoch !== this.epoch) return;
      const enriched = enrichStoreResults(hits, this.items);
      await warmImages(
        enriched.map((g) => (this.layout === "list" ? g.square : (g.cover ?? g.square))),
        { limit: GAMES_ART_PRELOAD },
      );
      if (run !== this.storeRun || epoch !== this.epoch) return;
      this.storeResults = hits;
      this.storeQuery = needle;
      void this.loadMissingPlaytime(enriched);
    } catch (error) {
      if (run === this.storeRun && epoch === this.epoch) {
        this.storeFailed = true;
        this.storeResults = [];
        app.fail(error);
      }
    } finally {
      if (run === this.storeRun && epoch === this.epoch) this.storeLoading = false;
    }
  }

  get(titleId: string | null): Game | undefined {
    if (!titleId) return undefined;
    return (
      this.storeItems.find((g) => g.titleId === titleId) ??
      this.libraryItems.find((g) => g.titleId === titleId) ??
      this.items.find((g) => g.titleId === titleId)
    );
  }

  openFromCapture(titleId: string | null, name: string) {
    void api.log(`open game from capture titleId=${titleId ?? "-"}`);
    app.go("games");
    this.query = { ...this.query, sources: { ...DEFAULT_SOURCES } };
    this.saveQuery();
    this.pendingOpen = { titleId, name };
    void this.ensureSources();
    if (this.loaded) this.resolvePendingOpen();
  }

  private resolvePendingOpen() {
    const pending = this.pendingOpen;
    if (!pending) return;
    this.pendingOpen = null;
    const match = this.items.find(
      (g) => (pending.titleId != null && g.titleId === pending.titleId) || g.name === pending.name,
    );
    if (match) this.openId = match.titleId;
    else app.fail(`${pending.name} isn't in your game history.`);
  }
}

export const games = new GameStore();
