<script lang="ts">
  import { onMount, tick } from "svelte";
  import GameRow from "../components/GameRow.svelte";
  import GameTile from "../components/GameTile.svelte";
  import Icon from "../components/Icon.svelte";
  import LoadMore from "../components/LoadMore.svelte";
  import PageHeader from "../components/PageHeader.svelte";
  import GameDetail from "./GameDetail.svelte";
  import type { Game } from "../lib/api";
  import { formatPlaytime } from "../lib/format";
  import { DEFAULT_QUERY, filterGames, isFiltered, PLATFORMS, summarize, type GameSort } from "../lib/games";
  import { games } from "../lib/games.svelte";
  import { GAMES_ART_PRELOAD, warmImages } from "../lib/images";

  let searchInput = $state<HTMLInputElement>();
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

  const STEP = GAMES_ART_PRELOAD;
  let limit = $state(STEP);
  const shown = $derived(filterGames(games.items, games.query, games.playtime));
  const visible = $derived(shown.slice(0, limit));
  const summary = $derived(summarize(shown, games.playtime));
  const filtered = $derived(isFiltered(games.query));

  async function showMore() {
    if (moreLoading) return;
    const next = Math.min(limit + STEP, shown.length);
    moreLoading = true;
    try {
      await warmImages(
        shown.slice(limit, next).map((g) => g.cover ?? g.square),
        { limit: STEP, timeoutMs: 800 },
      );
      limit = next;
    } finally {
      moreLoading = false;
    }
  }

  $effect(() => {
    void [
      games.query.sort,
      games.query.platform,
      games.query.status,
      games.query.onlyAchievements,
      games.query.onlyGamePass,
    ];
    games.saveQuery();
  });

  $effect(() => {
    // Back to the first screenful whenever the filter changes.
    void JSON.stringify(games.query);
    limit = STEP;
  });

  function clear() {
    games.query = { ...DEFAULT_QUERY, sort: games.query.sort };
  }

  onMount(() => {
    games.ensure();
    const focusSearch = () => {
      if (games.openId) void onclose().then(() => searchInput?.focus());
      else searchInput?.focus();
    };
    const refresh = () => {
      if (!games.openId) void games.refresh();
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

<div class="library" hidden={!!current}>
  <PageHeader title="Games">
    <label class="search">
      <Icon name="search" size={17} />
      <input
        bind:this={searchInput}
        bind:value={games.query.search}
        type="search"
        placeholder="Search games"
        aria-label="Search games (Ctrl+F)"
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
    <button
      class="btn icon-only"
      title="Refresh (Ctrl+R)"
      onclick={() => games.refresh()}
      disabled={games.loading}
    >
      <Icon name="refresh" />
    </button>
  </PageHeader>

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
    <button
      class="toggle"
      aria-pressed={games.query.onlyGamePass}
      onclick={() => (games.query.onlyGamePass = !games.query.onlyGamePass)}
    >
      Game Pass
    </button>
  </div>

  {#if games.loaded}
    <div class="stats" aria-live="polite">
      <span><Icon name="games" size={16} /> <b>{summary.count}</b> of {games.items.length}</span>
      <span class="gold">
        <Icon name="trophy" size={16} /> <b>{summary.gamerscore.toLocaleString("en-US")}</b> G
      </span>
      <span>
        <Icon name="clock" size={16} />
        {#if games.playtimeLoading}Loading playtime…{:else}<b>{formatPlaytime(summary.minutes) ?? "0 min"}</b> played{/if}
      </span>
      {#if filtered}<button class="link" onclick={clear}>Clear filters</button>{/if}
    </div>
  {/if}

  {#if games.loading && !games.loaded}
    <div class="empty">
      <div class="spinner"></div>
      <p>Loading your games…</p>
    </div>
  {:else if games.failed && !games.loaded}
    <div class="empty">
      <Icon name="games" size={40} />
      <h2>Couldn't load your games</h2>
      <button class="btn" onclick={() => games.refresh()}>Try again</button>
    </div>
  {:else if !shown.length}
    <div class="empty">
      <Icon name="games" size={40} />
      <h2>{filtered ? "No matches" : "No games"}</h2>
      {#if filtered}<button class="btn" onclick={clear}>Clear filters</button>{/if}
    </div>
  {:else if games.layout === "grid"}
    <div class="grid">
      {#each visible as game (game.titleId)}
        <GameTile {game} minutes={games.playtime[game.titleId]} {onopen} />
      {/each}
    </div>
  {:else}
    <div class="list">
      {#each visible as game (game.titleId)}
        <GameRow {game} minutes={games.playtime[game.titleId]} {onopen} />
      {/each}
    </div>
  {/if}
  {#if visible.length < shown.length}
    <LoadMore
      onmore={showMore}
      loading={moreLoading}
      label={`Show more (${Math.min(STEP, shown.length - visible.length)} of ${shown.length - visible.length})`}
    />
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
    border-bottom: 2px solid transparent;
  }
  .search:focus-within {
    border-bottom-color: var(--green);
  }
  .search input {
    flex: 1;
    min-width: 0;
    border: 0;
    background: transparent;
    color: var(--text);
    font: inherit;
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
  }
  .toggle:hover {
    background: var(--hover);
    color: var(--text);
  }
  .toggle[aria-pressed="true"] {
    background: var(--green);
    color: #fff;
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
</style>
