<script lang="ts">
  import { sticky } from "../lib/sticky";
  import { archive, type CaptureScope } from "../lib/archive.svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { demoMode, type Capture } from "../lib/api";
  import { confirmDelete } from "../lib/actions";
  import { captures } from "../lib/captures.svelte";
  import { dragOut } from "../lib/drag";
  import { app } from "../lib/state.svelte";
  import CaptureCard from "./CaptureCard.svelte";
  import CaptureViewer from "./CaptureViewer.svelte";
  import Icon from "./Icon.svelte";
  import LoadMore from "./LoadMore.svelte";

  /** How many saved captures are added at a time. All of them are known, but rarely needed. */
  const PAGE = 60;

  let {
    items,
    scope,
    saved = false,
    selecting = $bindable(false),
    ongame,
    min = 240,
  }: {
    scope: CaptureScope;
    items: Capture[];
    /** These are files, which Xbox may not know any more. */
    saved?: boolean;
    selecting?: boolean;
    ongame?: (item: Capture) => void;
    min?: number;
  } = $props();

  let open = $state<Capture | null>(null);
  let limit = $state(PAGE);
  const listed = $derived(saved ? items.slice(0, limit) : items);
  // In all-pages mode, track exceptions so loading more keeps the selection.
  let all = $state(false);
  const toggled = new SvelteSet<string>();
  const isChosen = (c: Capture) => all !== toggled.has(c.id);
  const chosen = $derived(items.filter(isChosen));
  const beyondPage = $derived(
    !saved && all && (scope.kind ? !captures.feeds[scope.kind].done : captures.hasMore),
  );

  function clearSelection() {
    all = false;
    toggled.clear();
  }

  $effect(() => {
    if (!selecting) clearSelection();
  });

  async function downloadSelected() {
    if (all) {
      const excluded = [...toggled];
      const what = scope.kind === "clip" ? "clips" : scope.kind === "screenshot" ? "screenshots" : "captures";
      const from = scope.game ? " for " + scope.game : "";
      if (
        !(await app.confirm({
          title: `Download selected ${what}${from}?`,
          body: demoMode
            ? "Simulate downloads across all matching pages. No files will be written."
            : "Includes older matching pages. Saved files and deselected captures will be skipped. This can use a lot of disk space.",
          action: "Download selected",
        }))
      )
        return;
      void archive.saveMatching(scope, excluded);
    } else if (await archive.saveAll(chosen)) {
      app.notify("Check download progress in Captures.");
    }
    selecting = false;
  }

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
    if (toggled.has(item.id)) toggled.delete(item.id);
    else toggled.add(item.id);
  }

  /** Like in a folder, a selected capture takes the others along. */
  function ondrag(event: MouseEvent, item: Capture) {
    if (selecting && isChosen(item)) void dragOut(event, item, chosen, beyondPage);
    else void dragOut(event, item);
  }

  async function deleteSelected() {
    if (await confirmDelete(chosen)) selecting = false;
  }

  async function deleteOne(item: Capture) {
    if (await confirmDelete([item])) open = null;
  }
</script>

{#if selecting}
  <div use:sticky={"selection"} class="selection" role="toolbar" aria-label="Selection">
    <strong>
      {beyondPage
        ? toggled.size
          ? `All pages · ${toggled.size} deselected`
          : "All pages selected"
        : `${chosen.length} selected`}
    </strong>
    <button
      class="btn ghost"
      onclick={() => {
        toggled.clear();
        all = true;
      }}
    >
      Select all
    </button>
    {#if all || chosen.length}<button class="btn ghost" onclick={clearSelection}>Clear</button>{/if}
    <span class="spacer">
      {#if saved && chosen.length && !demoMode}Drag them into another app.{/if}
    </span>
    {#if !saved}
      <button
        class="btn primary"
        disabled={(!chosen.length && !beyondPage) || !archive.ready || (all && archive.status.collecting)}
        onclick={downloadSelected}
      >
        <Icon name="download" size={16} /> Download selected
      </button>
      <button class="btn danger" disabled={!chosen.length} onclick={deleteSelected}>
        <Icon name="trash" size={17} />
        {beyondPage ? `Delete loaded (${chosen.length})` : "Delete"}
      </button>
    {/if}
    <button class="btn" onclick={() => (selecting = false)}>Done</button>
  </div>
{/if}

<div class="grid" style:--min={`${min}px`}>
  {#each listed as item (item.id)}
    <CaptureCard {item} {onopen} {ondrag} {saved} {selecting} selected={isChosen(item)} />
  {/each}
</div>

{#if saved}
  {#if items.length > limit}<LoadMore label="Show more" onmore={() => (limit += PAGE)} />{/if}
{:else if captures.hasMore && captures.loaded}
  <LoadMore onmore={() => captures.loadMore()} loading={captures.loading} />
{/if}

{#if open}
  <CaptureViewer
    item={open}
    {saved}
    onclose={() => (open = null)}
    ondelete={saved ? undefined : deleteOne}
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
    flex-wrap: wrap;
    top: var(--captures-height, 0px);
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
    color: var(--muted);
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(var(--min), 1fr));
    gap: 12px;
    padding: 0 var(--gutter);
  }
</style>
