<script lang="ts">
  import { onMount } from "svelte";
  import CaptureCard from "../components/CaptureCard.svelte";
  import CaptureViewer from "../components/CaptureViewer.svelte";
  import Icon from "../components/Icon.svelte";
  import PageHeader from "../components/PageHeader.svelte";
  import type { Capture, CaptureKind } from "../lib/api";
  import { captures } from "../lib/captures.svelte";

  type TypeFilter = "all" | CaptureKind;
  let type = $state<TypeFilter>("all");
  let game = $state("all");

  const games = $derived(
    [...new Set(captures.items.map((c) => c.titleName))].sort((a, b) => a.localeCompare(b)),
  );
  const shown = $derived(
    captures.items.filter(
      (c) => (type === "all" || c.kind === type) && (game === "all" || c.titleName === game),
    ),
  );

  let { ongame }: { ongame?: (item: Capture) => void } = $props();
  let open = $state<Capture | null>(null);
  const onopen = (item: Capture) => (open = item);

  onMount(() => {
    captures.ensure();
    const refresh = () => void captures.refresh();
    window.addEventListener("app:refresh", refresh);
    return () => window.removeEventListener("app:refresh", refresh);
  });
</script>

<PageHeader
  title="Captures"
  subtitle={captures.loaded ? `${shown.length} of ${captures.items.length}` : undefined}
>
  <div class="segmented" role="group" aria-label="Type">
    {#each [["all", "All"], ["clip", "Clips"], ["screenshot", "Screenshots"]] as [value, label] (value)}
      <button aria-pressed={type === value} onclick={() => (type = value as TypeFilter)}>{label}</button>
    {/each}
  </div>
  <select class="select" bind:value={game} aria-label="Game">
    <option value="all">All games</option>
    {#each games as name (name)}<option value={name}>{name}</option>{/each}
  </select>
  <button
    class="btn icon-only"
    title="Refresh (Ctrl+R)"
    onclick={() => captures.refresh()}
    disabled={captures.loading}
  >
    <Icon name="refresh" />
  </button>
</PageHeader>

{#if captures.loading && !captures.loaded}
  <div class="empty">
    <div class="spinner"></div>
    <p>Loading your clips and screenshots…</p>
  </div>
{:else if !shown.length}
  <div class="empty">
    <Icon name="captures" size={40} />
    <h2>No captures</h2>
    <p>Refresh to load your uploaded clips and screenshots.</p>
  </div>
{:else}
  <div class="grid">
    {#each shown as item (item.id)}
      <CaptureCard {item} {onopen} />
    {/each}
  </div>
{/if}

{#if open}
  <CaptureViewer
    item={open}
    onclose={() => (open = null)}
    ongame={ongame
      ? (item) => {
          open = null;
          ongame(item);
        }
      : undefined}
  />
{/if}

<style>
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(250px, 1fr));
    gap: 18px;
    padding: 6px 32px 40px;
  }
</style>
