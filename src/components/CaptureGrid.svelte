<script lang="ts">
  import { SvelteSet } from "svelte/reactivity";
  import type { Capture } from "../lib/api";
  import { confirmDelete } from "../lib/actions";
  import { captures } from "../lib/captures.svelte";
  import { app } from "../lib/state.svelte";
  import CaptureCard from "./CaptureCard.svelte";
  import CaptureViewer from "./CaptureViewer.svelte";
  import Icon from "./Icon.svelte";
  import LoadMore from "./LoadMore.svelte";

  let {
    items,
    selecting = $bindable(false),
    ongame,
    min = 240,
  }: { items: Capture[]; selecting?: boolean; ongame?: (item: Capture) => void; min?: number } = $props();

  let open = $state<Capture | null>(null);
  const selected = new SvelteSet<string>();
  const chosen = $derived(items.filter((c) => selected.has(c.id)));

  $effect(() => {
    if (!selecting) selected.clear();
  });

  $effect(() => {
    if (!selecting) return;
    return app.registerBack(() => {
      selecting = false;
      return true;
    });
  });

  function onopen(item: Capture) {
    if (!selecting) {
      open = item;
      return;
    }
    if (selected.has(item.id)) selected.delete(item.id);
    else selected.add(item.id);
  }

  async function deleteSelected() {
    if (await confirmDelete(chosen)) selecting = false;
  }

  async function deleteOne(item: Capture) {
    if (await confirmDelete([item])) open = null;
  }
</script>

{#if selecting}
  <div class="selection" role="toolbar" aria-label="Selection">
    <strong>{chosen.length} selected</strong>
    <button class="btn ghost" onclick={() => items.forEach((c) => selected.add(c.id))}>Select all</button>
    {#if chosen.length}<button class="btn ghost" onclick={() => selected.clear()}>Clear</button>{/if}
    <span class="spacer"></span>
    <button class="btn danger" disabled={!chosen.length} onclick={deleteSelected}>
      <Icon name="trash" size={17} /> Delete
    </button>
    <button class="btn" onclick={() => (selecting = false)}>Done</button>
  </div>
{/if}

<div class="grid" style:--min={`${min}px`}>
  {#each items as item (item.id)}
    <CaptureCard {item} {onopen} {selecting} selected={selected.has(item.id)} />
  {/each}
</div>

{#if captures.hasMore && captures.loaded}
  <LoadMore onmore={() => captures.loadMore()} loading={captures.loading} />
{/if}

{#if open}
  <CaptureViewer
    item={open}
    onclose={() => (open = null)}
    ondelete={deleteOne}
    ongame={ongame
      ? (item) => {
          open = null;
          ongame(item);
        }
      : undefined}
  />
{/if}

<style>
  .selection {
    position: sticky;
    top: 0;
    z-index: 5;
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0 var(--gutter) 12px;
    padding: 6px 6px 6px 14px;
    background: var(--raised);
    border-radius: var(--radius);
  }
  .spacer {
    flex: 1;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(var(--min), 1fr));
    gap: 12px;
    padding: 0 var(--gutter);
  }
</style>
