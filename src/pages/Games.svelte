<script lang="ts">
  import { onMount, tick } from "svelte";
  import GameRow from "../components/GameRow.svelte";
  import GameTile from "../components/GameTile.svelte";
  import Icon from "../components/Icon.svelte";
  import PageHeader from "../components/PageHeader.svelte";
  import GameDetail from "./GameDetail.svelte";
  import type { Game } from "../lib/api";
  import { formatPlaytime } from "../lib/format";
  import { DEFAULT_QUERY, filterGames, isFiltered, PLATFORMS, summarize, type GameSort } from "../lib/games";
  import { games } from "../lib/games.svelte";

  let searchInput = $state<HTMLInputElement>();
  let scrollTop = 0;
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

  const shown = $derived(filterGames(games.items, games.query, games.playtime));
  const summary = $derived(summarize(shown, games.playtime));
  const filtered = $derived(isFiltered(games.query));

  $effect(() => {
    void [
      games.query.sort,
      games.query.platform,
      games.query.status,
      games.query.onlyAchievements,
      games.query.onlyGamePass,
      games.query.includeApps,
    ];
    games.saveQuery();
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
    <button
      class="toggle"
      aria-pressed={games.query.includeApps}
      onclick={() => (games.query.includeApps = !games.query.includeApps)}
    >
      Include apps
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
  {:else if !shown.length}
    <div class="empty">
      <Icon name="games" size={40} />
      <h2>{filtered ? "No matches" : "No games"}</h2>
      {#if filtered}<button class="btn" onclick={clear}>Clear filters</button>{/if}
    </div>
  {:else if games.layout === "grid"}
    <div class="grid">
      {#each shown as game (game.titleId)}
        <GameTile {game} minutes={games.playtime[game.titleId]} {onopen} />
      {/each}
    </div>
  {:else}
    <div class="list">
      {#each shown as game (game.titleId)}
        <GameRow {game} minutes={games.playtime[game.titleId]} {onopen} />
      {/each}
    </div>
  {/if}
</div>

<style>
  .search {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 38px;
    padding: 0 12px;
    width: 240px;
    border-radius: 10px;
    border: 1px solid var(--line);
    background: var(--surface);
    color: var(--muted);
    cursor: text;
  }
  .search:focus-within {
    border-color: var(--green-bright);
    box-shadow: 0 0 0 4px rgba(63, 196, 63, 0.18);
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
    gap: 8px;
    padding: 0 32px 12px;
  }
  .field {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--muted);
  }
  .toggle {
    height: 38px;
    padding: 0 14px;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    border-radius: 999px;
    border: 1px solid var(--line);
    background: var(--surface);
    color: var(--muted);
    font-weight: 600;
  }
  .toggle[aria-pressed="true"] {
    background: rgba(63, 196, 63, 0.16);
    border-color: var(--green-bright);
    color: var(--text);
  }
  .stats {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 22px;
    margin: 0 32px 16px;
    padding: 10px 16px;
    border-radius: 12px;
    background: linear-gradient(90deg, rgba(16, 124, 16, 0.22), rgba(255, 255, 255, 0.03));
    border: 1px solid rgba(63, 196, 63, 0.2);
    color: var(--muted);
    font-size: 14px;
  }
  .stats span {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .stats b {
    color: var(--text);
  }
  .stats .gold b,
  .stats .gold {
    color: var(--gold);
  }
  .link {
    margin-left: auto;
    border: 0;
    background: none;
    color: var(--green-bright);
    font-weight: 700;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(168px, 1fr));
    gap: 18px;
    padding: 4px 32px 40px;
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 0 24px 40px;
  }
</style>
