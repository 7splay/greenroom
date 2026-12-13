<script lang="ts">
  import { onMount, tick } from "svelte";
  import GameRow from "../components/GameRow.svelte";
  import GameTile from "../components/GameTile.svelte";
  import Icon from "../components/Icon.svelte";
  import PageHeader from "../components/PageHeader.svelte";
  import GameDetail from "./GameDetail.svelte";
  import type { Game } from "../lib/api";
  import { formatPlaytime } from "../lib/format";
  import {
    DEFAULT_QUERY,
    filterGames,
    filterStoreGames,
    isFiltered,
    PLATFORMS,
    SOURCE_CHIPS,
    summarize,
    type GameSort,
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
  const current = $derived(games.get(games.openId));

  function onopen(game: Game) {
    scrollTop = scroller()?.scrollTop ?? 0;
    games.openId = game.titleId;
    void tick().then(() => scroller()?.scrollTo({ top: 0 }));
  }

  async function onclose() {
    const id = games.openId;
    games.openId = null;
    await tick();
    scroller()?.scrollTo({ top: scrollTop });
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

  const STEP = GAMES_ART_PRELOAD;
  let limit = $state(STEP);
  const storeMode = $derived(games.searchingStore);
  const library = $derived(games.libraryItems);
  const libraryShown = $derived(filterGames(library, games.query, games.playtime));
  const storeShown = $derived(filterStoreGames(games.storeItems, games.storeFilter, games.storePlatform));
  const storeHidden = $derived(games.storeItems.length - storeShown.length);
  const shown = $derived(storeMode ? storeShown : libraryShown);
  const visible = $derived(storeMode ? shown : shown.slice(0, limit));
  const summary = $derived(summarize(shown, games.playtime));
  const filtered = $derived(isFiltered(games.query));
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
  const canShowMore = $derived(!storeMode && (limit < shown.length || games.hasMoreGamePass));

  async function showMore() {
    if (moreLoading || !canShowMore) return;
    moreLoading = true;
    try {
      if (limit >= shown.length && games.hasMoreGamePass) {
        await games.loadMoreGamePass();
      }
      const updated = filterGames(games.libraryItems, games.query, games.playtime);
      if (!updated.length) {
        limit = 0;
        return;
      }
      const next = Math.min(Math.max(limit, 0) + STEP, updated.length);
      if (next <= limit) {
        // No more hydrated rows; stop unless Game Pass still has unread ids (handled next scroll).
        if (!games.hasMoreGamePass) limit = updated.length;
        return;
      }
      await warmImages(
        updated.slice(limit, next).map((g) => g.cover ?? g.square),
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
    const gap = 240;
    const rootBox = root.getBoundingClientRect();
    const elBox = el.getBoundingClientRect();
    return elBox.top < rootBox.bottom + gap;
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
      { root, rootMargin: "240px", threshold: 0 },
    );
    io.observe(el);
    return () => io.disconnect();
  });

  $effect(() => {
    void [
      games.query.sort,
      games.query.platform,
      games.query.status,
      games.query.onlyAchievements,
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
    limit = STEP;
  });

  $effect(() => {
    games.scheduleStoreSearch(games.query.search);
  });

  function clear() {
    games.query = { ...DEFAULT_QUERY, sort: games.query.sort };
    games.saveQuery();
    games.scheduleStoreSearch("");
    void games.ensureSources();
  }

  function retry() {
    if (storeMode) games.scheduleStoreSearch(games.query.search);
    else games.retrySelected();
  }

  onMount(() => {
    games.ensure();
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
      window.removeEventListener("app:search", focusSearch);
      window.removeEventListener("app:refresh", refresh);
    };
  });
</script>

{#if current}
  {#key current.titleId}<GameDetail game={current} {onclose} />{/key}
{/if}

<div class="page" hidden={!!current}>
  <PageHeader title="Games">
    <label class="search">
      <Icon name="search" size={17} />
      <input
        bind:this={searchInput}
        bind:value={games.query.search}
        type="search"
        placeholder="Search Microsoft Store"
        aria-label="Search Microsoft Store (Ctrl+F)"
        spellcheck="false"
      />
    </label>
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
          onchange={(e) => games.setStoreFilter((e.currentTarget as HTMLSelectElement).value as StoreFilter)}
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
      <label class="field">
        <Icon name="sort" size={16} />
        <select class="select" bind:value={games.query.sort} aria-label="Sort">
          {#each SORTS as [value, label] (value)}<option {value}>{label}</option>{/each}
        </select>
      </label>
      <select class="select" bind:value={games.query.platform} aria-label="Platform">
        <option value="all">All platforms</option>
        {#each PLATFORMS as platform (platform)}<option value={platform}>{platform}</option>{/each}
      </select>
      <select class="select" bind:value={games.query.status} aria-label="Status">
        <option value="all">Any status</option>
        <option value="completed">Completed</option>
        <option value="inProgress">In progress</option>
        <option value="notStarted">Not started</option>
      </select>
      <button
        class="toggle"
        aria-pressed={games.query.onlyAchievements}
        onclick={() => (games.query.onlyAchievements = !games.query.onlyAchievements)}
      >
        <Icon name="trophy" size={15} /> Has achievements
      </button>
    </div>
  {/if}

  {#if catalogReady}
    <div class="stats" aria-live="polite">
      <span>
        <Icon name="games" size={16} />
        {#if storeMode}
          <b>{shown.length}</b> store result{shown.length === 1 ? "" : "s"}
          {#if storeHidden > 0}<span class="muted"> · {storeHidden} filtered out</span>{/if}
          {#if games.storeLoading}<span class="muted"> · searching…</span>{/if}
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
        <button class="link" onclick={clear}>{storeMode ? "Clear search" : "Clear filters"}</button>
      {/if}
    </div>
  {/if}

  {#if catalogLoading}
    <div class="empty">
      <div class="spinner"></div>
      <p>{storeMode ? "Searching the Microsoft Store…" : "Loading your library…"}</p>
    </div>
  {:else if catalogFailed}
    <div class="empty">
      <Icon name="games" size={40} />
      <h2>{storeMode ? "Couldn't search the store" : "Couldn't load your library"}</h2>
      <button class="btn" onclick={retry}>Try again</button>
    </div>
  {:else if !shown.length}
    <div class="empty">
      <Icon name="games" size={40} />
      <h2>{storeMode || filtered ? "No matches" : "No games"}</h2>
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
      {:else if filtered}
        <button class="btn" onclick={clear}>Clear filters</button>
      {:else if games.query.sources.installed && !games.query.sources.played}
        <p>Turn on remote features and install games on a console to see them here.</p>
      {/if}
    </div>
  {:else if games.layout === "grid"}
    <div class="grid">
      {#each visible as game (game.titleId)}
        <GameTile {game} minutes={games.playtime[game.titleId]} gpTier={games.gamePassTier(game)} {onopen} />
      {/each}
    </div>
  {:else}
    <div class="list">
      {#each visible as game (game.titleId)}
        <GameRow {game} minutes={games.playtime[game.titleId]} gpTier={games.gamePassTier(game)} {onopen} />
      {/each}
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
  .toggle {
    height: 36px;
    padding: 0 12px;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    border-radius: var(--radius);
    border: 0;
    background: var(--raised);
    color: var(--muted);
    font-weight: 600;
    cursor: pointer;
  }
  .toggle:hover {
    background: var(--hover);
    color: var(--text);
  }
  .toggle[aria-pressed="true"] {
    background: var(--green);
    color: #fff;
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
