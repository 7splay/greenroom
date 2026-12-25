<script lang="ts">
  import { archive } from "../lib/archive.svelte";
  import type { Capture } from "../lib/api";
  import { formatDuration, relativeTime } from "../lib/format";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";

  let {
    item,
    onopen,
    selecting = false,
    selected = false,
  }: { item: Capture; onopen: (item: Capture) => void; selecting?: boolean; selected?: boolean } = $props();
  const duration = $derived(formatDuration(item.durationSeconds));
</script>

<button
  class="card"
  class:selected
  onclick={() => onopen(item)}
  title={item.titleName}
  role={selecting ? "checkbox" : undefined}
  aria-checked={selecting ? selected : undefined}
  data-capture-id={item.id}
>
  <div class="thumb">
    <Cover src={item.thumbnail} placeholder={item.kind === "clip" ? "film" : "image"} />
    <span class="badge">
      <Icon name={item.kind === "clip" ? "play" : "image"} size={12} stroke={2.6} />
      {duration ?? (item.kind === "clip" ? "Clip" : "Screenshot")}
    </span>
    {#if !selecting && archive.files.has(item.id)}
      <span class="badge saved" title="Saved locally"><Icon name="check" size={14} /> Saved</span>
    {/if}
    {#if item.state}<span class="chip warn status">
        {item.state === "PendingUpload" ? "Uploading" : item.state}
      </span>{/if}
    {#if selecting}
      <span class="check" aria-hidden="true">
        {#if selected}<Icon name="check" size={16} stroke={3} />{/if}
      </span>
    {/if}
  </div>
  <div class="meta">
    <strong>{item.titleName}</strong>
    <span>{relativeTime(item.date)}</span>
  </div>
</button>

<style>
  .card {
    position: relative;
    display: flex;
    flex-direction: column;
    width: 100%;
    padding: 0;
    border: 0;
    border-radius: var(--radius);
    background: var(--surface);
    overflow: hidden;
    text-align: left;
    outline: 2px solid transparent;
    transition: background 0.1s;
  }
  .card:hover {
    background: var(--raised);
  }
  .card.selected::after {
    content: "";
    position: absolute;
    inset: 0;
    z-index: 2;
    border: 3px solid var(--green);
    border-radius: inherit;
    pointer-events: none;
  }
  .thumb {
    position: relative;
    aspect-ratio: 16 / 9;
    overflow: hidden;
  }
  .thumb :global(img) {
    transition: transform 0.2s ease-out;
  }
  .badge {
    position: absolute;
    left: 6px;
    bottom: 6px;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 2px 6px;
    border-radius: 2px;
    background: rgba(0, 0, 0, 0.75);
    font-size: 12px;
    font-weight: 600;
  }
  .badge.saved {
    top: 6px;
    bottom: auto;
  }
  .status {
    position: absolute;
    right: 6px;
    bottom: 6px;
  }
  .check {
    position: absolute;
    top: 8px;
    right: 8px;
    width: 24px;
    height: 24px;
    display: grid;
    place-items: center;
    border-radius: 2px;
    border: 2px solid #fff;
    background: rgba(0, 0, 0, 0.55);
  }
  .selected .check {
    background: var(--green);
    border-color: var(--green);
  }
  .meta {
    display: flex;
    flex-direction: column;
    gap: 1px;
    padding: 8px 10px 10px;
    min-width: 0;
  }
  strong {
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .meta span {
    color: var(--muted);
    font-size: 12px;
  }
</style>
