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
  import { archive } from "../lib/archive.svelte";
  import { captures } from "../lib/captures.svelte";

  /** What Xbox has, and what is saved on this computer. */
  type Tab = "all" | CaptureKind | "saved";
  let tab = $state<Tab>("all");
  let game = $state("all");
  let selecting = $state(false);

  const kind = $derived(tab === "clip" || tab === "screenshot" ? tab : null);
  const source = $derived(tab === "saved" ? archive.saved : captures.items);
  const games = $derived([...new Set(source.map((c) => c.titleName))].sort((a, b) => a.localeCompare(b)));
  const shown = $derived(
    source.filter((c) => (!kind || c.kind === kind) && (game === "all" || c.titleName === game)),
  );
  const count = (kind: CaptureKind) => captures.items.filter((c) => c.kind === kind).length;
  const tabs: Array<{ id: Tab; label: string; count: number | null }> = $derived([
    { id: "all", label: "All", count: captures.loaded ? captures.items.length : null },
    { id: "clip", label: "Clips", count: captures.loaded ? count("clip") : null },
    { id: "screenshot", label: "Screenshots", count: captures.loaded ? count("screenshot") : null },
    { id: "saved", label: "Saved", count: archive.ready ? archive.saved.length : null },
  ]);

  let { ongame }: { ongame?: (item: Capture) => void } = $props();

  $effect(() => {
    // The chosen game can vanish after a refresh or delete, and the other tabs have other games.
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
    {#each tabs as { id, label, count } (id)}
      <button
        role="tab"
        aria-selected={tab === id}
        onclick={() => {
          if (tab === id) return;
          tab = id;
          resetScroll();
          // Saved files are there without Xbox, so an error would only be in the way.
          void captures.refresh(id === "saved");
        }}
      >
        {label}{#if count !== null}<span class="count">{count}</span>{/if}
      </button>
    {/each}
  </div>
</div>
<Transfers />

<div class="body">
  {#if shown.length}
    {#key JSON.stringify([game, tab])}
      <CaptureGrid
        items={shown}
        saved={tab === "saved"}
        bind:selecting
        {ongame}
        scope={{ kind, game: game === "all" ? null : game }}
      />
    {/key}
  {:else if tab === "saved"}
    <div class="empty">
      <Icon name="folder" size={40} />
      <h2>No saved captures</h2>
      {#if archive.status.manualOnly}
        <p>Greenroom couldn't read what it saved. Choose Retry loading history in Settings.</p>
      {:else}
        <p>
          Downloads and backups show up here, even after Xbox deletes them. Files on a drive come back once
          it's connected.
        </p>
      {/if}
    </div>
  {:else if captures.loading && !captures.loaded}
    <div class="empty">
      <div class="spinner"></div>
      <p>Loading your clips and screenshots…</p>
    </div>
  {:else}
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
