import type { StorageBaseline } from "./downloads";
import { SvelteMap, SvelteSet } from "svelte/reactivity";
import { api, errorText, type Game, type GamePassNews, type InstalledApp } from "./api";
import {
  availableLibraryCount,
  compareEntryDates,
  DEFAULT_QUERY,
  DEFAULT_SOURCES,
  enrichStoreResults,
  filterGames,
  indexTitleDates,
  isGamePick,
  matchingGames,
  shuffled,
  isNumericTitleId,
  lowestGamePassTier,
  mergeInstalledGames,
  mergeLibrary,
  normalizeSources,
  onPassList,
  tierDifference,
  toggleSource,
  type GamePassBadge,
  type GamePassTier,
  type GameQuery,
  type LibrarySources,
  type PassDates,
  type PassList,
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
const HOUR = 3600_000;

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
  /** Already requested products, including unavailable editions. */
  fetched: string[];
  loading: boolean;
  hydrating: boolean;
  loaded: boolean;
  failed: boolean;
};

function emptyTier(): TierState {
  return { ids: [], items: [], fetched: [], loading: false, hydrating: false, loaded: false, failed: false };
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
    return { ...DEFAULT_QUERY, ...rest, sources: normalizeSources(sources), search: "", passList: "all" };
  } catch {
    return { ...DEFAULT_QUERY };
  }
}

class GameStore {
  items = $state<Game[]>([]);
  storageReports = new SvelteMap<string, StorageBaseline>();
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
      this.resetDates();
      this.resetNews();
      this.items = [];
      this.installedApps = [];
      this.storageReports.clear();
      this.pendingInstalls = new SvelteMap();
      this.playtime = {};
      this.playtimeRequested.clear();
      this.playtimeRun = 0;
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
    return !this.gamePassSelected && this.query.search.trim().length > 0;
  }

  /** Drops cached Game Pass lists and Store search hits (e.g. after changing Store region). */
  resetCatalog() {
    this.resetDates();
    this.resetNews();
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
  readonly tierIdSets = $derived({
    essential: new Set(this.essentialState.ids.map((id) => id.trim().toLowerCase())),
    premium: new Set(this.premiumState.ids.map((id) => id.trim().toLowerCase())),
    ultimate: new Set(this.ultimateState.ids.map((id) => id.trim().toLowerCase())),
  });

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
  ensureTierIndex(again = false) {
    for (const tier of ["essential", "premium", "ultimate"] as const) {
      const state = this.tierState(tier);
      if ((state.loaded && !again) || state.loading) continue;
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
          if (this.gamePassOnly && !latest.fetched.length && ids.length > 0 && !latest.hydrating) {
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
          this.setTierState(tier, { ...latest, loading: false, failed: latest.failed || !latest.loaded });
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

  private catalogs = $derived({
    essential: this.essentialState,
    premium: this.premiumState,
    ultimate: this.ultimateState,
  });
  private premiumOnly = $derived(tierDifference("premium", this.catalogs));
  private ultimateOnly = $derived(tierDifference("ultimate", this.catalogs));
  private tierExclusions = $derived(
    !this.query.excludeLowerTiers
      ? null
      : this.query.sources.gamePassUltimate
        ? this.ultimateOnly
        : this.query.sources.gamePassPremium
          ? this.premiumOnly
          : null,
  );

  /** New and leaving games of every tier. */
  private news = $state.raw<GamePassNews | null>(null);
  private newsFailed = $state(false);
  private newsAsked = 0;

  private resetNews() {
    this.news = null;
    this.newsFailed = false;
    this.newsAsked = 0;
  }

  private async loadNews() {
    const epoch = this.catalogEpoch;
    this.newsAsked = Date.now();
    this.newsFailed = false;
    try {
      const news = await api.gamePassNews();
      if (epoch === this.catalogEpoch) this.news = news;
    } catch (error) {
      if (epoch !== this.catalogEpoch) return;
      this.newsFailed = !this.news;
      void api.log(`gamepass news unavailable: ${errorText(error)}`);
    }
  }

  // Game Pass changes every other week, and the window can stay open for longer than that.
  private ensureNews() {
    if (Date.now() - this.newsAsked < (this.news ? 6 * HOUR : HOUR / 6)) return;
    if (this.news) this.ensureTierIndex(true);
    void this.loadNews();
  }

  /** The part of the selected tier being browsed; null means all of it. */
  private selection = $derived.by(() => {
    const list = this.query.passList;
    const tier = this.tierExclusions;
    if (list === "all" || (tier && tier.status !== "ready")) return tier;
    const dates = this.news?.[list];
    if (!dates)
      return { status: this.newsFailed ? "failed" : "loading", ids: [], products: new Set<string>() };
    const ids = onPassList(tier?.ids ?? this.tierState(this.selectedTier).ids, list, dates);
    return { status: "ready", ids, products: new Set(ids.map((id) => id.trim().toLowerCase())) };
  });

  /** How many games of the selected tier are on a short list, once that is known. */
  passListCount(list: PassList): number | null {
    const tier = this.tierExclusions ?? this.tierState(this.selectedTier);
    const known = "status" in tier ? tier.status === "ready" : tier.loaded;
    return list !== "all" && known && this.news ? onPassList(tier.ids, list, this.news[list]).length : null;
  }

  get passListFailed() {
    return this.query.passList !== "all" && this.newsFailed;
  }

  /** The short lists have an order of their own. */
  readonly order = $derived.by((): Pick<GameQuery, "sort" | "reverse"> => {
    const { passList, sort, reverse } = this.query;
    return passList === "all" ? { sort, reverse } : { sort: "dateAdded", reverse: passList === "leaving" };
  });
  private byEntryDate = $derived(this.query.passList === "all" && this.query.sort === "dateAdded");

  private catalogTitles = $state.raw<Record<string, string>>({});
  dates = $state.raw<PassDates>({});
  /** The dates that games are sorted by and labeled with. */
  readonly listDates = $derived(
    this.query.passList === "all" ? this.dates : (this.news?.[this.query.passList] ?? {}),
  );
  private loadingDates = $state(false);
  private failedDates = $state(false);

  private resetDates() {
    this.dates = {};
    this.catalogTitles = {};
    this.loadingDates = false;
    this.failedDates = false;
  }

  private historyFilter = $derived(
    this.gamePassOnly &&
      (this.query.status === "inProgress" ||
        this.query.status === "completed" ||
        this.query.status === "hasData"),
  );

  private indexCandidates = $derived.by(() => {
    if (!this.gamePassSelected || (!this.historyFilter && !this.byEntryDate)) return [];
    return this.selection?.ids ?? this.tierState(this.selectedTier).ids;
  });

  readonly titleDates = $derived(indexTitleDates(this.listDates, this.catalogTitles, this.indexCandidates));
  private missingDates = $derived(
    this.indexCandidates.map((id) => id.trim().toLowerCase()).filter((id) => !Object.hasOwn(this.dates, id)),
  );

  get checkingEditions() {
    return this.historyFilter && !this.byEntryDate && !this.failedDates && this.missingDates.length > 0;
  }

  get datesFailed() {
    return this.byEntryDate && this.failedDates && this.missingDates.length > 0;
  }

  async ensureDates() {
    const ids = this.missingDates;
    if (!ids.length || this.loadingDates || this.failedDates) return;
    const epoch = this.catalogEpoch;
    this.loadingDates = true;
    try {
      const { dates, titleIds } = await api.gamePassDates(ids.map((id) => id.toUpperCase()));
      if (epoch !== this.catalogEpoch) return;
      this.catalogTitles = { ...this.catalogTitles, ...titleIds };
      this.dates = { ...this.dates, ...Object.fromEntries(ids.map((id) => [id, dates[id] ?? null])) };
    } catch {
      if (epoch === this.catalogEpoch) this.failedDates = true;
    } finally {
      if (epoch === this.catalogEpoch) this.loadingDates = false;
    }
  }

  private difference = $derived.by(() => {
    const base = this.selection;
    if (!this.indexCandidates.length) return base;
    const byDate = this.byEntryDate;
    if (byDate && this.missingDates.length)
      return { status: this.datesFailed ? "failed" : "loading", ids: [], products: new Set<string>() };
    const dates = this.dates;
    const reverse = this.query.reverse;
    let candidates = this.indexCandidates;
    const status = this.query.status;
    if (this.historyFilter) {
      if (!this.loaded && !this.failed) return { status: "loading", ids: [], products: new Set<string>() };
      // The date index already identifies most titles. Keep unknown editions
      // eligible for the full Store lookup and its alternate matching rules.
      const history = this.items.filter((g) =>
        status === "hasData" ? g.hasAchievements : g.completion === status,
      );
      const titles = new Set(history.map((g) => g.titleId));
      const products = new Set(history.map((g) => g.productId?.trim().toLowerCase()));
      const pending = this.checkingEditions;
      candidates = candidates.filter((id) => {
        const product = id.trim().toLowerCase();
        const title = this.catalogTitles[product];
        // Start with exact history matches while the edition index is in flight.
        // On index failure, fall back to ordinary paging for unresolved IDs.
        return (
          products.has(product) || (title ? titles.has(title) : !pending || Object.hasOwn(dates, product))
        );
      });
    }
    const ids = byDate
      ? [...candidates].sort((a, b) =>
          compareEntryDates(dates[a.trim().toLowerCase()], dates[b.trim().toLowerCase()], reverse),
        )
      : candidates;
    return { status: "ready", ids, products: new Set(ids.map((id) => id.trim().toLowerCase())) };
  });

  get comparisonFailed() {
    return this.difference?.status === "failed";
  }

  /** Intersection (AND) of every currently selected source. */
  readonly libraryItems = $derived.by((): Game[] => {
    const s = this.query.sources;
    const diff = this.difference;
    if (diff && diff.status !== "ready") return [];
    let products = diff?.products;
    // Previously cached cards can be far down the new order. Show only the
    // continuous loaded portion so subsequent pages never jump ahead of them.
    if (this.gamePassOnly && this.order.sort === "dateAdded" && diff && !this.query.search.trim()) {
      const fetched = new Set(this.tierState(this.selectedTier).fetched);
      products = new SvelteSet<string>();
      for (const id of diff.ids) {
        if (!fetched.has(id)) break;
        products.add(id.trim().toLowerCase());
      }
    }
    const rows = (items: Game[]) =>
      products ? items.filter((g) => products.has(g.productId?.trim().toLowerCase() ?? "")) : items;
    const merged = mergeLibrary(
      this.query.sources,
      {
        played: this.items,
        installed: this.installed,
        essential: rows(this.essentialState.items),
        premium: rows(this.premiumState.items),
        ultimate: rows(this.ultimateState.items),
      },
      {
        essential: s.gamePassEssential && this.essentialState.loaded ? this.activeTierIds : undefined,
        premium: s.gamePassPremium && this.premiumState.loaded ? this.activeTierIds : undefined,
        ultimate: s.gamePassUltimate && this.ultimateState.loaded ? this.activeTierIds : undefined,
      },
    );
    if (!this.gamePassOnly || !this.items.length) return merged;
    const enriched = enrichStoreResults(merged, this.items);
    if (!this.historyFilter || !diff) return enriched;
    // Render known matches from title history immediately. Replace them with
    // Store cards as pricing and edition-specific artwork arrive.
    const shown = new Set(enriched.map((g) => g.titleId));
    const known = this.items.filter(
      (g) => g.isGame && !shown.has(g.titleId) && diff.products.has(g.productId?.trim().toLowerCase() ?? ""),
    );
    return [...enriched, ...known.map((g) => ({ ...g, isGamePass: true }))];
  });

  /** Filters and sorts rows for the page. */
  arrange(rows: Game[]): Game[] {
    return filterGames(
      rows,
      { ...this.query, ...this.order },
      this.playtime,
      this.listDates,
      this.titleDates,
    );
  }

  private get activeTierIds(): string[] {
    if (this.difference) return this.difference.ids;
    const s = this.query.sources;
    if (s.gamePassEssential) return this.essentialState.ids;
    if (s.gamePassPremium) return this.premiumState.ids;
    if (s.gamePassUltimate) return this.ultimateState.ids;
    return [];
  }

  // Store search can find a name before its catalog page has been opened.
  // Never admit a Store hit without a matching product in the active tier.
  readonly searchLibrary = $derived.by(() => {
    const library = this.libraryItems;
    if (!this.gamePassOnly || !this.query.search.trim() || this.storeQuery !== this.query.search.trim())
      return library;
    const ids = new Set(this.activeTierIds.map((id) => id.trim().toLowerCase()));
    const titles = new Set(library.map((game) => game.titleId));
    const hits = this.storeItems.filter(
      (game) => game.productId && ids.has(game.productId.trim().toLowerCase()) && !titles.has(game.titleId),
    );
    return hits.length ? [...library, ...hits.map((hit) => ({ ...hit, isGamePass: true }))] : library;
  });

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
      const matches = matchingGames(enrichStoreResults(batchGames, this.items), this.query).filter(
        isGamePick,
      );
      fallback ??= matches[0];
      const pick = matches.find((game) => game.titleId !== previous);
      if (pick) return pick;
    }
    return fallback;
  }

  /** Size of the active library (total SIGLS count when browsing a Game Pass tier alone). */
  get availableCount(): number {
    if (this.gamePassOnly) return this.selection?.ids.length ?? this.tierState(this.selectedTier).ids.length;
    return availableLibraryCount(this.libraryItems);
  }

  sourceCount(key: keyof LibrarySources): number | null {
    if (this.query.excludeLowerTiers && (key === "gamePassUltimate" || key === "gamePassPremium")) {
      const exclusive = key === "gamePassUltimate" ? this.ultimateOnly : this.premiumOnly;
      return exclusive.status === "ready" ? exclusive.ids.length : null;
    }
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
    if (this.difference?.status === "loading") return true;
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
    if (this.comparisonFailed || this.pageFailed) return true;
    const s = this.query.sources;
    return (
      ((s.played || this.historyFilter) && this.failed && !this.loaded) ||
      (s.installed && this.installedFailed && !this.installedLoaded) ||
      (s.gamePassEssential && this.essentialState.failed && !this.essentialState.loaded) ||
      (s.gamePassPremium && this.premiumState.failed && !this.premiumState.loaded) ||
      (s.gamePassUltimate && this.ultimateState.failed && !this.ultimateState.loaded)
    );
  }

  get catalogReady(): boolean {
    if (this.difference && this.difference.status !== "ready") return false;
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

  get pageFailed() {
    const s = this.query.sources;
    const tier = s.gamePassEssential
      ? this.essentialState
      : s.gamePassPremium
        ? this.premiumState
        : this.ultimateState;
    return this.gamePassOnly && tier.loaded && tier.failed;
  }

  private get selectedTier(): GamePassTier {
    const s = this.query.sources;
    return s.gamePassEssential ? "essential" : s.gamePassPremium ? "premium" : "ultimate";
  }

  private remainingIds = $derived.by(() => {
    if (!this.gamePassOnly || this.pageFailed) return [];
    const fetched = new Set(this.tierState(this.selectedTier).fetched);
    return this.activeTierIds.filter((id) => !fetched.has(id));
  });

  get hasMoreGamePass(): boolean {
    return this.remainingIds.length > 0;
  }

  saveQuery() {
    const { search: _search, passList: _passList, ...rest } = this.query;
    globalThis.localStorage?.setItem(QUERY_KEY, JSON.stringify(rest));
  }

  setLayout(layout: "grid" | "list") {
    this.layout = layout;
    globalThis.localStorage?.setItem(LAYOUT_KEY, layout);
  }

  toggleSource(key: keyof LibrarySources) {
    const sources = toggleSource(this.query.sources, key);
    this.query = { ...this.query, sources };
    if (!this.gamePassSelected) {
      this.query.passList = "all";
      if (this.query.sort === "dateAdded") {
        this.query.sort = "lastPlayed";
        this.query.reverse = false;
      }
    }
    this.saveQuery();
    void this.ensureSources();
    if (key === "installed" && sources.installed && this.installedLoaded) void this.refreshInstalled();
    if (sources.played && this.loaded && (key === "played" || !sources[key])) void this.refresh(true);
  }

  // Revalidate personal data without resetting the paged Game Pass catalog.
  refreshLibrary() {
    const { played, installed } = this.query.sources;
    if (played || installed) void this.refresh(true);
    if (installed) void this.refreshInstalled();
  }

  async refresh(background = false, scope: "all" | "history" = "all") {
    if (this.loading) return;
    const epoch = this.epoch;
    const initial = !this.loaded;
    this.loading = true;
    this.failed = false;
    try {
      const games = await api.listGames();
      if (epoch !== this.epoch) return;
      void warmImages(
        games.map((g) => (this.layout === "list" ? g.square : (g.cover ?? g.square))),
        { limit: GAMES_ART_PRELOAD },
      );
      if (epoch !== this.epoch) return;
      this.items = games;
      this.loaded = true;
      if (!games.length && !background) app.notify("No games returned.");
      this.resolvePendingOpen();
      if (scope === "all" || this.playtimeRun === 0) void this.loadPlaytime(games);
      if (background || initial) return;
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
    if (current.loading || current.hydrating) return;
    const epoch = this.catalogEpoch;
    this.setTierState(tier, { ...emptyTier(), loading: true });
    try {
      const ids = await api.gamePassIds(tier);
      if (epoch !== this.catalogEpoch) return;
      this.setTierState(tier, {
        ids,
        items: [],
        fetched: [],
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
    if (!state.loaded || state.hydrating || tier !== this.selectedTier) return 0;
    const epoch = this.catalogEpoch;
    const slice = this.remainingIds.slice(0, count);
    if (!slice.length) return 0;
    this.setTierState(tier, { ...state, hydrating: true });
    try {
      const products = new SvelteMap<string, Game>();
      for (const other of ["essential", "premium", "ultimate"] as const) {
        if (other === tier) continue;
        for (const row of this.tierState(other).items) {
          if (row.productId) products.set(row.productId.toLowerCase(), row);
        }
      }
      const missing = slice.filter((id) => !products.has(id.toLowerCase()));
      if (missing.length) {
        for (const row of await api.gamePassProducts(missing)) {
          if (row.productId) products.set(row.productId.toLowerCase(), row);
        }
      }
      if (epoch !== this.catalogEpoch) return 0;
      const games = slice.flatMap((id) => products.get(id.toLowerCase()) ?? []);
      if (!this.query.search.trim())
        void warmImages(games.map((g) => (this.layout === "list" ? g.square : (g.cover ?? g.square))));
      const latest = this.tierState(tier);
      // Preserve alternate products until tier exclusion has run. mergeLibrary
      // deduplicates titles after removing products from the lower tiers.
      this.setTierState(tier, {
        ...latest,
        items: [...latest.items, ...games],
        fetched: [...latest.fetched, ...slice],
        hydrating: false,
      });
      return games.length;
    } catch (error) {
      if (epoch === this.catalogEpoch) {
        this.setTierState(tier, { ...this.tierState(tier), hydrating: false, failed: true });
        app.fail(error);
      }
      return 0;
    }
  }

  // Advance one page at a time so navigation or a filter change stops the scan.
  async searchNextPage() {
    if (!this.hasMoreGamePass || this.gamePassHydrating || !this.catalogReady) return;
    await this.hydrateTier(this.selectedTier);
  }

  async loadMoreGamePass() {
    if (!this.hasMoreGamePass) return 0;
    return this.hydrateTier(this.selectedTier);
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
              if (this.installedLoaded) throw error;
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
    if ((s.played || this.gamePassOnly) && !this.loaded && !this.loading) void this.refresh();
    if (s.installed && !this.installedLoaded && !this.installedLoading) void this.refreshInstalled();
    if (this.gamePassSelected) this.ensureNews();
    const ensureTier = (on: boolean, tier: GamePassTier, state: TierState) => {
      if (!on) return;
      if (!state.loaded && !state.loading) void this.refreshTier(tier);
      else if (
        this.gamePassOnly &&
        state.loaded &&
        !state.failed &&
        !state.fetched.length &&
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
    const listFailed = this.passListFailed;
    if (this.gamePassSelected) void this.loadNews();
    if (listFailed) {
      this.ensure();
      return;
    }
    if (this.datesFailed) {
      this.failedDates = false;
      void this.ensureDates();
      return;
    }
    if (this.pageFailed) {
      const tier = this.selectedTier;
      this.setTierState(tier, { ...this.tierState(tier), failed: false });
      void this.searchNextPage();
      return;
    }
    if (this.comparisonFailed) {
      this.ensure();
      return;
    }
    const s = this.query.sources;
    if (s.played || this.historyFilter) void this.refresh();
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
      void warmImages(
        enriched.map((g) => (this.layout === "list" ? g.square : (g.cover ?? g.square))),
        { limit: GAMES_ART_PRELOAD },
      );
      if (run !== this.storeRun || epoch !== this.epoch) return;
      this.storeResults = hits;
      this.storeQuery = needle;
      if (this.searchingStore) void this.loadMissingPlaytime(enriched);
    } catch (error) {
      if (run === this.storeRun && epoch === this.epoch) {
        this.storeFailed = true;
        this.storeResults = [];
        if (this.searchingStore) app.fail(error);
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
    this.query = { ...this.query, passList: "all", sources: { ...DEFAULT_SOURCES } };
    if (this.query.sort === "dateAdded") {
      this.query.sort = "lastPlayed";
      this.query.reverse = false;
    }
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
