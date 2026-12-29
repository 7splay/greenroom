<script lang="ts">
  import { sticky } from "../lib/sticky";
  import { autoRefresh } from "../lib/auto-refresh";
  import { onMount, tick } from "svelte";
  import GameRow from "../components/GameRow.svelte";
  import GameTile from "../components/GameTile.svelte";
  import Icon from "../components/Icon.svelte";
  import PageHeader from "../components/PageHeader.svelte";
  import GameDetail from "./GameDetail.svelte";
  import type { Game } from "../lib/api";
  import { app } from "../lib/state.svelte";
  import { formatPlaytime } from "../lib/format";
  import {
    DEFAULT_QUERY,
    entryDate,
    filterStoreGames,
    isFiltered,
    isGamePick,
    PASS_LISTS,
    passDateLabel,
    PLATFORMS,
    SOURCE_CHIPS,
    summarize,
    type GameSort,
    type PassList,
    type StoreFilter,
    type StorePlatform,
  } from "../lib/games";
  import { games } from "../lib/games.svelte";
  import { GAMES_ART_PRELOAD, warmImages } from "../lib/images";

  let searchInput = $state<HTMLInputElement>();
  let sentinel = $state<HTMLDivElement>();
  let scrollTop = 0;
  let moreLoading = $state(false);
  const scroller = () => document.querySelector("main");
  // Keep the opened row while Store results or catalog pages are being replaced.
  let selected = $state.raw<Game | null>(null);
  const current = $derived(
    selected && selected.titleId === games.openId ? selected : games.get(games.openId),
  );

  let randomButton = $state<HTMLButtonElement>();
  let picking = $state(false);
  let randomDetail = $state(false);
  let pickRun = 0;
  let previousPick: string | null = null;

  function cancelPick() {
    pickRun++;
    picking = false;
  }

  function onopen(game: Game, random = false) {
    cancelPick();
    randomDetail = random;
    if (!current) scrollTop = scroller()?.scrollTop ?? 0;
    selected = game;
    games.openId = game.titleId;
    void tick().then(() => scroller()?.scrollTo({ top: 0 }));
  }

  async function onclose() {
    cancelPick();
    const fromRandom = randomDetail;
    randomDetail = false;
    const id = games.openId;
    games.openId = null;
    selected = null;
    if (!storeMode && games.query.sources.installed) void games.refreshInstalled();
    await tick();
    scroller()?.scrollTo({ top: scrollTop });
    if (fromRandom) {
      randomButton?.focus({ preventScroll: true });
      return;
    }
    document
      .querySelector<HTMLElement>(`[data-title-id="${CSS.escape(id ?? "")}"]`)
      ?.focus({ preventScroll: true });
  }

  const SORTS: Array<[GameSort, string]> = [
    ["lastPlayed", "Last played"],
    ["timePlayed", "Time played"],
    ["name", "Name"],
    ["completion", "Completion"],
    ["achievements", "Achievements"],
  ];

  const IN_LIST: Record<PassList, string> = {
    all: "in catalog",
    added: "recently added",
    leaving: "leaving soon",
  };

  const STORE_FILTERS: Array<[StoreFilter, string]> = [
    ["gamesAndDlc", "Games & DLCs"],
    ["games", "Games only"],
    ["all", "All store items"],
    ["addons", "DLCs & add-ons"],
  ];

  const STORE_PLATFORMS: Array<[StorePlatform, string]> = [
    ["xbox", "All Xbox"],
    ["Xbox Series", "Xbox Series"],
    ["Xbox One", "Xbox One"],
    ["PC", "PC"],
    ["all", "All platforms"],
  ];

  const ascending = $derived((games.query.sort === "name") !== games.query.reverse);
  const STEP = GAMES_ART_PRELOAD;
  const LOOKAHEAD = 2200;
  let limit = $state(STEP);
  const storeMode = $derived(games.searchingStore);
  const library = $derived(games.searchLibrary);
  function dateLabel(game: Game) {
    if (games.order.sort !== "dateAdded") return undefined;
    return passDateLabel(entryDate(game, games.listDates, games.titleDates), games.query.passList);
  }
  const libraryShown = $derived(games.arrange(library));
  const storeShown = $derived(filterStoreGames(games.storeItems, games.storeFilter, games.storePlatform));
  const storeHidden = $derived(games.storeItems.length - storeShown.length);
  const shown = $derived(storeMode ? storeShown : libraryShown);
  const visible = $derived(storeMode ? shown : shown.slice(0, limit));
  const summary = $derived(summarize(shown, games.playtime));
  const filtered = $derived(isFiltered(games.query));
  // The tier has nothing on this list, whatever the other filters are.
  const nothing = $derived(
    games.passListCount(games.query.passList) !== 0
      ? null
      : games.query.passList === "leaving"
        ? "Nothing is leaving soon"
        : "Nothing new",
  );
  const catalogLoading = $derived(
    storeMode ? games.storeLoading && !games.storeItems.length : games.catalogLoading,
  );
  const catalogFailed = $derived(
    storeMode ? games.storeFailed && !games.storeItems.length : games.catalogFailed,
  );
  const catalogReady = $derived(
    storeMode ? !games.storeLoading || games.storeItems.length > 0 : games.catalogReady,
  );
  // Game Pass pages only when a Game Pass chip is on — Played alone never pulls the catalog.
  const tierSearch = $derived(games.gamePassOnly && !!games.query.search.trim());
  let exhaustive = $state(false);
  $effect(() => {
    void [
      games.query.search,
      games.query.passList,
      games.query.sources.gamePassEssential,
      games.query.sources.gamePassPremium,
      games.query.sources.gamePassUltimate,
    ];
    exhaustive = false;
  });
  $effect(() => {
    if (!current) void games.ensureDates();
  });
  const scanningTier = $derived(games.hasMoreGamePass && (!shown.length || (tierSearch && exhaustive)));
  $effect(() => {
    if (
      current ||
      !scanningTier ||
      games.gamePassHydrating ||
      !catalogReady ||
      moreLoading ||
      (tierSearch && games.storeLoading)
    )
      return;
    const timer = setTimeout(() => void games.searchNextPage(), 0);
    return () => clearTimeout(timer);
  });
  const canShowMore = $derived(
    !storeMode && (limit < shown.length || (!tierSearch && !scanningTier && games.hasMoreGamePass)),
  );

  const choices = $derived(shown.filter(isGamePick));
  const useTier = $derived(!tierSearch && games.gamePassOnly && games.hasMoreGamePass);
  const canPick = $derived(
    !catalogLoading &&
      !catalogFailed &&
      !(storeMode && games.storeLoading) &&
      (choices.length > 0 ||
        (useTier &&
          (games.query.status === "all" ||
            games.query.status === "noData" ||
            games.query.status === "notStarted"))),
  );

  // A changed search or category invalidates any outstanding catalog request.
  $effect(() => {
    void [JSON.stringify(games.query), games.storeFilter, games.storePlatform];
    cancelPick();
  });

  async function pickRandom() {
    if (picking || !canPick) return;
    const run = ++pickRun;
    picking = true;
    try {
      let pick: Game | undefined;
      if (useTier) {
        pick = await games.pickTierGame(previousPick, () => run !== pickRun);
        if (current && pick?.titleId === previousPick) pick = undefined;
      } else {
        const alternatives = choices.filter((game) => game.titleId !== previousPick);
        pick = alternatives[Math.floor(Math.random() * alternatives.length)];
      }
      if (run !== pickRun) return;
      if (!pick && !current) pick = choices[0];
      if (!pick) {
        app.notify(current ? "No other games match these filters." : "No games match these filters.");
        return;
      }
      previousPick = pick.titleId;
      onopen(pick, true);
    } catch (error) {
      if (run === pickRun) app.fail(error);
    } finally {
      if (run === pickRun) picking = false;
    }
  }

  // Prepare one page ahead, including square artwork in list mode.
  $effect(() => {
    if (current || storeMode || !shown.length || moreLoading || games.gamePassHydrating) return;
    const upcoming = shown.slice(limit, limit + STEP);
    const layout = games.layout;
    const fetchCatalog = !tierSearch && !scanningTier && !upcoming.length && games.hasMoreGamePass;
    const timer = setTimeout(() => {
      if (fetchCatalog) void games.loadMoreGamePass();
      else void warmImages(upcoming.map((game) => (layout === "list" ? game.square : game.cover)));
    }, 100);
    return () => clearTimeout(timer);
  });

  async function showMore() {
    if (current || moreLoading || games.gamePassHydrating || !canShowMore) return;
    moreLoading = true;
    try {
      if (limit >= shown.length && games.hasMoreGamePass) {
        await games.loadMoreGamePass();
      }
      const updated = games.arrange(games.searchLibrary);
      if (!updated.length) {
        limit = STEP;
        return;
      }
      const next = Math.min(Math.max(limit, 0) + STEP, updated.length);
      if (next <= limit) {
        // No more hydrated rows; stop unless Game Pass still has unread ids (handled next scroll).
        if (!games.hasMoreGamePass) limit = updated.length;
        return;
      }
      void warmImages(
        updated.slice(limit, next).map((g) => (games.layout === "list" ? g.square : g.cover)),
        { limit: STEP, timeoutMs: 800 },
      );
      limit = next;
    } finally {
      moreLoading = false;
    }
  }

  $effect(() => {
    // Keep the window inside the current filtered list when sources/filters shrink it.
    if (shown.length > 0 && limit > shown.length) limit = shown.length;
  });

  function sentinelInView(): boolean {
    const el = sentinel;
    const root = scroller();
    if (!el || !root) return false;
    const rootBox = root.getBoundingClientRect();
    const elBox = el.getBoundingClientRect();
    return elBox.top < rootBox.bottom + LOOKAHEAD;
  }

  // Keep loading while the sentinel stays on screen (IO alone won't re-fire if it never left).
  $effect(() => {
    void [limit, shown.length, canShowMore, moreLoading, games.gamePassHydrating, current];
    if (current || !canShowMore || moreLoading || games.gamePassHydrating) return;
    if (sentinelInView()) void showMore();
  });

  // Paged auto-load when the bottom sentinel scrolls into the main scroller.
  $effect(() => {
    const el = sentinel;
    const root = scroller();
    if (!el || !root || current) return;
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) void showMore();
      },
      { root, rootMargin: `0px 0px ${LOOKAHEAD}px 0px`, threshold: 0 },
    );
    io.observe(el);
    return () => io.disconnect();
  });

  $effect(() => {
    void [
      games.query.sort,
      games.query.platform,
      games.query.status,
      games.query.reverse,
      games.query.excludeLowerTiers,
      games.query.sources.played,
      games.query.sources.installed,
      games.query.sources.gamePassEssential,
      games.query.sources.gamePassPremium,
      games.query.sources.gamePassUltimate,
    ];
    games.saveQuery();
  });

  $effect(() => {
    void JSON.stringify(games.query);
    void games.storeFilter;
    void games.storePlatform;
    scroller()?.scrollTo({ top: 0 });
    limit = STEP;
  });

  $effect(() => {
    games.scheduleStoreSearch(storeMode || tierSearch ? games.query.search : "");
  });

  function clear() {
    if (games.query.search.trim()) {
      games.query.search = "";
      return;
    }
    games.query =
      games.query.sort === "dateAdded"
        ? { ...DEFAULT_QUERY }
        : { ...DEFAULT_QUERY, sort: games.query.sort, reverse: games.query.reverse };
    games.saveQuery();
    games.scheduleStoreSearch("");
    void games.ensureSources();
  }

  function retry() {
    if (storeMode) games.scheduleStoreSearch(games.query.search);
    else games.retrySelected();
  }

  onMount(() => {
    const updateLibrary = () => {
      if (current) return;
      if (storeMode) {
        if (games.storeFailed && !games.storeLoading) retry();
        return;
      }
      games.ensureSources();
      games.refreshLibrary();
    };
    updateLibrary();
    games.ensure();
    const stop = autoRefresh(120_000, updateLibrary);
    const focusSearch = () => {
      if (games.openId) void onclose().then(() => searchInput?.focus());
      else searchInput?.focus();
    };
    const refresh = () => {
      if (!games.openId) retry();
    };
    window.addEventListener("app:search", focusSearch);
    window.addEventListener("app:refresh", refresh);
    return () => {
      cancelPick();
      stop();
      window.removeEventListener("app:search", focusSearch);
      window.removeEventListener("app:refresh", refresh);
    };
  });
</script>

{#if current}
  {#key current.titleId}<GameDetail
      game={current}
      {onclose}
      onrandom={randomDetail && (choices.length > 1 || useTier) ? pickRandom : undefined}
      {picking}
    />{/key}
{/if}

<div class="page" hidden={!!current}>
  <div class="sticky-filters" use:sticky={"games"}>
    <PageHeader title="Games">
      <label class="search">
        <Icon name="search" size={17} />
        <input
          bind:this={searchInput}
          bind:value={games.query.search}
          type="search"
          placeholder={games.gamePassSelected ? "Search Game Pass" : "Search Microsoft Store"}
          aria-label={games.gamePassSelected
            ? "Search Game Pass (Ctrl+F)"
            : "Search Microsoft Store (Ctrl+F)"}
          spellcheck="false"
        />
      </label>
      <button
        class="btn"
        bind:this={randomButton}
        onclick={pickRandom}
        disabled={!canPick || picking}
        aria-busy={picking}
        title="Pick a game matching the current filters"
      >
        <Icon name="shuffle" size={17} />
        {picking ? "Picking…" : "Random game"}
      </button>
      <div class="segmented" role="group" aria-label="Layout">
        <button aria-pressed={games.layout === "grid"} onclick={() => games.setLayout("grid")} title="Grid">
          <Icon name="grid" size={17} />
        </button>
        <button aria-pressed={games.layout === "list"} onclick={() => games.setLayout("list")} title="List">
          <Icon name="list" size={17} />
        </button>
      </div>
      <button class="btn icon-only" title="Refresh (Ctrl+R)" onclick={retry} disabled={catalogLoading}>
        <Icon name="refresh" />
      </button>
    </PageHeader>

    {#if storeMode}
      <div class="filters">
        <label class="field">
          <Icon name="filter" size={16} />
          <select
            class="select"
            value={games.storeFilter}
            aria-label="Store item type"
            onchange={(e) =>
              games.setStoreFilter((e.currentTarget as HTMLSelectElement).value as StoreFilter)}
          >
            {#each STORE_FILTERS as [value, label] (value)}<option {value}>{label}</option>{/each}
          </select>
        </label>
        <select
          class="select"
          value={games.storePlatform}
          aria-label="Store platform"
          onchange={(e) =>
            games.setStorePlatform((e.currentTarget as HTMLSelectElement).value as StorePlatform)}
        >
          {#each STORE_PLATFORMS as [value, label] (value)}<option {value}>{label}</option>{/each}
        </select>
      </div>
    {:else}
      <div class="sources" role="group" aria-label="Library sources">
        {#each SOURCE_CHIPS as chip (chip.key)}
          {@const count = games.sourceCount(chip.key)}
          <button
            class="source"
            aria-pressed={games.query.sources[chip.key]}
            onclick={() => games.toggleSource(chip.key)}
          >
            {chip.label}{#if count != null}<span class="count">{count}</span>{/if}
          </button>
        {/each}
      </div>

      <div class="filters">
        {#if games.gamePassSelected}
          <div class="segmented" role="group" aria-label="Game Pass list">
            {#each PASS_LISTS as { key, label } (key)}
              {@const count = games.passListCount(key)}
              <button
                aria-pressed={games.query.passList === key}
                onclick={() => (games.query.passList = key)}
              >
                {label}{#if count != null}<span class="count">{count}</span>{/if}
              </button>
            {/each}
          </div>
        {/if}
        {#if games.query.passList === "all"}
          <div class="field">
            <select
              class="select"
              bind:value={games.query.sort}
              aria-label="Sort"
              onchange={(event) => {
                if (event.currentTarget.value === "dateAdded") games.query.reverse = false;
              }}
            >
              {#if games.gamePassSelected}<option
                  value="dateAdded"
                  title="Earliest reported Game Pass entry across plans"
                >
                  Date added
                </option>{/if}
              {#each SORTS as [value, label] (value)}<option {value}>{label}</option>{/each}
            </select>
            <button
              class="btn icon-only"
              onclick={() => (games.query.reverse = !games.query.reverse)}
              title={ascending ? "Sort descending" : "Sort ascending"}
              aria-label={ascending ? "Sort descending" : "Sort ascending"}
            >
              <Icon name={ascending ? "sortAscending" : "sortDescending"} size={18} />
            </button>
          </div>
        {/if}
        <select class="select" bind:value={games.query.platform} aria-label="Platform">
          <option value="all">All platforms</option>
          {#each PLATFORMS as platform (platform)}<option value={platform}>{platform}</option>{/each}
        </select>
        <select class="select" bind:value={games.query.status} aria-label="Status">
          <option value="all">Any status</option>
          <option value="hasData">Has achievement data</option>
          <option value="noData">No achievement data</option>
          <option value="completed">Completed</option>
          <option value="inProgress">In progress</option>
          <option value="notStarted">No unlocks yet</option>
        </select>
        {#if games.query.sources.gamePassPremium || games.query.sources.gamePassUltimate}
          <button
            class="btn"
            aria-pressed={games.query.excludeLowerTiers}
            title={games.query.sources.gamePassUltimate
              ? "Hide games included in Essential or Premium"
              : "Hide games included in Essential"}
            onclick={() => {
              games.query.excludeLowerTiers = !games.query.excludeLowerTiers;
              if (games.query.excludeLowerTiers) games.ensureTierIndex();
            }}
          >
            Exclude lower tiers
          </button>
        {/if}
      </div>
    {/if}
  </div>
  {#if catalogReady}
    <div class="stats" aria-live="polite">
      <span>
        <Icon name="games" size={16} />
        {#if storeMode}
          <b>{shown.length}</b> store result{shown.length === 1 ? "" : "s"}
          {#if storeHidden > 0}<span class="muted"> · {storeHidden} filtered out</span>{/if}
          {#if games.storeLoading}<span class="muted"> · searching…</span>{/if}
        {:else if scanningTier}
          <b>{shown.length}</b> found · Searching Game Pass…
        {:else if games.gamePassOnly}
          <b>{shown.length}</b>
          {shown.length === 1 ? "match" : "matches"}{games.hasMoreGamePass || games.checkingEditions
            ? " so far"
            : ""}
          <span class="muted">
            · {games.availableCount.toLocaleString("en-US")}
            {IN_LIST[games.query.passList]}
          </span>
          {#if games.gamePassHydrating}<span class="muted"> · loading…</span>{/if}
        {:else if games.availableCount > shown.length}
          <b>{shown.length}</b> of {games.availableCount.toLocaleString("en-US")} available
          {#if games.gamePassHydrating}<span class="muted"> · loading…</span>{/if}
        {:else if visible.length < shown.length}
          <b>{visible.length}</b> of {shown.length}
        {:else}
          <b>{shown.length}</b>
          {#if games.gamePassHydrating}<span class="muted"> · loading…</span>{/if}
        {/if}
      </span>
      {#if !storeMode}
        <span class="gold">
          <Icon name="trophy" size={16} /> <b>{summary.gamerscore.toLocaleString("en-US")}</b> G
        </span>
        <span>
          <Icon name="clock" size={16} />
          {#if games.playtimeLoading && games.query.sources.played}
            Loading playtime…
          {:else}<b>{formatPlaytime(summary.minutes) ?? "0 min"}</b> played{/if}
        </span>
      {/if}
      {#if filtered || storeMode}
        <button class="link" onclick={clear}>
          {games.query.search.trim() ? "Clear search" : "Clear filters"}
        </button>
      {/if}
    </div>
  {/if}

  {#if catalogLoading || ((scanningTier || games.checkingEditions) && !shown.length && !catalogFailed)}
    <div class="empty">
      <div class="spinner"></div>
      <p>
        {storeMode
          ? "Searching the Microsoft Store…"
          : games.gamePassSelected && games.order.sort === "dateAdded" && catalogLoading
            ? "Checking Game Pass dates…"
            : scanningTier || games.checkingEditions
              ? "Checking Game Pass for matches…"
              : "Loading your library…"}
      </p>
    </div>
  {:else if catalogFailed}
    <div class="empty">
      <Icon name="games" size={40} />
      <h2>
        {storeMode
          ? "Couldn't search the store"
          : games.passListFailed
            ? "Couldn't load this Game Pass list"
            : games.datesFailed
              ? "Couldn’t load Game Pass dates"
              : games.comparisonFailed
                ? "Couldn't compare Game Pass tiers"
                : "Couldn't load your library"}
      </h2>
      <button class="btn" onclick={retry}>Try again</button>
    </div>
  {:else if !shown.length}
    <div class="empty">
      <Icon name="games" size={40} />
      <h2>{nothing ?? (storeMode || filtered ? "No matches" : "No games")}</h2>
      {#if storeMode}
        {#if storeHidden > 0}
          <p>{storeHidden} item{storeHidden === 1 ? "" : "s"} hidden by the current Store filters.</p>
          <button
            class="btn"
            onclick={() => {
              games.setStoreFilter("all");
              games.setStorePlatform("all");
            }}
          >
            Show all store items
          </button>
        {:else}
          <p>Try another name. Open a result to install it on a console.</p>
          <button class="btn" onclick={clear}>Clear search</button>
        {/if}
      {:else if nothing}
        <button class="btn" onclick={() => (games.query.passList = "all")}>Show all games</button>
      {:else if games.gamePassSelected && (games.query.sources.played || games.query.sources.installed)}
        <p>Played and Installed narrow the selected Game Pass catalog.</p>
        <button
          class="btn"
          onclick={() => {
            games.query.sources = { ...games.query.sources, played: false, installed: false };
            games.ensureSources();
          }}
        >
          Search full tier
        </button>
      {:else if filtered}
        <button class="btn" onclick={clear}>
          {games.query.search.trim() ? "Clear search" : "Clear filters"}
        </button>
      {:else if games.query.sources.installed && !games.query.sources.played}
        <p>Turn on remote features and install games on a console to see them here.</p>
      {/if}
    </div>
  {:else if games.layout === "grid"}
    <div class="grid">
      {#each visible as game (game.titleId)}
        <GameTile
          {game}
          note={dateLabel(game)}
          minutes={games.playtime[game.titleId]}
          gpTier={games.gamePassTier(game)}
          {onopen}
        />
      {/each}
    </div>
  {:else}
    <div class="list">
      {#each visible as game (game.titleId)}
        <GameRow
          {game}
          note={dateLabel(game)}
          minutes={games.playtime[game.titleId]}
          gpTier={games.gamePassTier(game)}
          {onopen}
        />
      {/each}
    </div>
  {/if}
  {#if tierSearch && shown.length && games.hasMoreGamePass && !exhaustive}
    <div class="more-results">
      <button class="btn" onclick={() => (exhaustive = true)}>Search remaining Game Pass titles</button>
    </div>
  {/if}
  {#if canShowMore}
    <div class="sentinel" bind:this={sentinel} aria-hidden="true">
      {#if moreLoading || games.gamePassHydrating}
        <div class="spinner"></div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .more-results {
    text-align: center;
    padding: 16px;
  }
  .search {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 36px;
    padding: 0 10px;
    width: 240px;
    border-radius: var(--radius);
    background: var(--raised);
    color: var(--muted);
    cursor: text;
  }
  .search:focus-within {
    outline: 2px solid var(--green);
    outline-offset: -2px;
  }
  .search input {
    flex: 1;
    min-width: 0;
    border: 0;
    background: transparent;
    color: var(--text);
    font: inherit;
  }
  .search input:focus-visible {
    outline: none;
  }
  .sources {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    padding: 0 var(--gutter) 10px;
  }
  .source {
    height: 34px;
    padding: 0 14px;
    border: 0;
    border-radius: var(--radius);
    background: var(--raised);
    color: var(--muted);
    font-weight: 600;
    cursor: pointer;
  }
  .source:hover {
    background: var(--hover);
    color: var(--text);
  }
  .source[aria-pressed="true"] {
    background: var(--green);
    color: #fff;
  }
  .count {
    margin-left: 6px;
    opacity: 0.85;
    font-variant-numeric: tabular-nums;
  }
  .segmented .count {
    margin-left: 0;
  }
  .muted {
    color: var(--muted);
  }
  .filters {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    padding: 0 var(--gutter) 12px;
  }
  .field {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--muted);
  }
  .empty p {
    margin: 8px 0 0;
    color: var(--muted);
    max-width: 28rem;
    text-align: center;
  }
  .stats {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 24px;
    margin: 0 var(--gutter) 16px;
    padding: 10px 0;
    border-top: 1px solid var(--line);
    border-bottom: 1px solid var(--line);
    color: var(--muted);
  }
  .stats span {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .stats b {
    color: var(--text);
    font-weight: 600;
  }
  .link {
    margin-left: auto;
    border: 0;
    background: none;
    color: var(--green-bright);
    font-weight: 600;
  }
  .link:hover {
    text-decoration: underline;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(160px, 1fr));
    gap: 12px;
    padding: 0 var(--gutter) 8px;
  }
  .list {
    display: flex;
    flex-direction: column;
    padding: 0 var(--gutter) 8px;
  }
  .sentinel {
    display: flex;
    justify-content: center;
    align-items: center;
    min-height: 48px;
    padding: 12px var(--gutter) 24px;
  }
</style>
