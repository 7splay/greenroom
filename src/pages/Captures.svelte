<script lang="ts">
  import { sticky } from "../lib/sticky";
  import Transfers from "../components/Transfers.svelte";
  import { autoRefresh } from "../lib/auto-refresh";
  import { onMount } from "svelte";
  import CaptureGrid from "../components/CaptureGrid.svelte";
  import Icon from "../components/Icon.svelte";
  import LoadMore from "../components/LoadMore.svelte";
  import PageHeader from "../components/PageHeader.svelte";
  import { openFolder } from "../lib/actions";
  import { demoMode, type Capture, type CaptureKind } from "../lib/api";
  import { captures } from "../lib/captures.svelte";

  type TypeFilter = "all" | CaptureKind;
  let type = $state<TypeFilter>("all");
  let game = $state("all");
  let selecting = $state(false);

  const games = $derived(
    [...new Set(captures.items.map((c) => c.titleName))].sort((a, b) => a.localeCompare(b)),
  );
  const shown = $derived(
    captures.items.filter(
      (c) => (type === "all" || c.kind === type) && (game === "all" || c.titleName === game),
    ),
  );
  const counts = $derived({
    all: captures.items.length,
    clip: captures.items.filter((c) => c.kind === "clip").length,
    screenshot: captures.items.filter((c) => c.kind === "screenshot").length,
  });

  let { ongame }: { ongame?: (item: Capture) => void } = $props();

  $effect(() => {
    // The chosen game can vanish after a refresh or delete.
    if (game !== "all" && !games.includes(game)) game = "all";
  });

  $effect(() => {
    if (!shown.length) selecting = false;
  });

  function resetScroll() {
    document.querySelector("main")?.scrollTo({ top: 0 });
  }

  onMount(() => {
    void captures.refresh();
    const refresh = () => void captures.refresh();
    const stop = autoRefresh(30_000, () => {
      if (!selecting && !captures.loading) void captures.refresh(true);
    });
    window.addEventListener("app:refresh", refresh);
    return () => {
      stop();
      window.removeEventListener("app:refresh", refresh);
    };
  });
</script>

<div class="sticky-filters" use:sticky={"captures"}>
  <PageHeader title="Captures">
    <select class="select" bind:value={game} onchange={resetScroll} aria-label="Game">
      <option value="all">All games</option>
      {#each games as name (name)}<option value={name}>{name}</option>{/each}
    </select>
    {#if !demoMode}
      <button class="btn" title="Open the folder with your saved captures" onclick={() => openFolder()}>
        <Icon name="folder" size={17} /> Open folder
      </button>
    {/if}
    <button
      class="btn"
      aria-pressed={selecting}
      onclick={() => (selecting = !selecting)}
      disabled={!shown.length}
    >
      <Icon name="select" size={17} /> Select
    </button>
    <button
      class="btn icon-only"
      title="Refresh (Ctrl+R)"
      onclick={() => captures.refresh()}
      disabled={captures.loading}
    >
      <Icon name="refresh" size={18} />
    </button>
  </PageHeader>

  <div class="tabs" role="tablist" aria-label="Type">
    {#each [["all", "All"], ["clip", "Clips"], ["screenshot", "Screenshots"]] as [value, label] (value)}
      <button
        role="tab"
        aria-selected={type === value}
        onclick={() => {
          if (type === value) return;
          type = value as TypeFilter;
          resetScroll();
          void captures.refresh();
        }}
      >
        {label}{#if captures.loaded}<span class="count">{counts[value as TypeFilter]}</span>{/if}
      </button>
    {/each}
  </div>
</div>
<Transfers />

<div class="body">
  {#if captures.loading && !captures.loaded}
    <div class="empty">
      <div class="spinner"></div>
      <p>Loading your clips and screenshots…</p>
    </div>
  {:else if !shown.length}
    <div class="empty">
      <Icon name="captures" size={40} />
      <h2>No captures</h2>
      {#if captures.items.length && captures.hasMore}
        <p>None of the loaded captures match. Load more to look further back.</p>
      {:else}
        <p>Refresh to load your uploaded clips and screenshots.</p>
      {/if}
    </div>
    {#if captures.loaded && captures.hasMore}
      <LoadMore onmore={() => captures.loadMore()} loading={captures.loading} />
    {/if}
  {:else}
    {#key JSON.stringify([game, type])}
      <CaptureGrid
        items={shown}
        bind:selecting
        {ongame}
        scope={{ kind: type === "all" ? null : type, game: game === "all" ? null : game }}
      />
    {/key}
  {/if}
</div>

<style>
  .tabs {
    margin: 0 var(--gutter);
  }
  .body {
    padding: 16px 0 24px;
  }
</style>
