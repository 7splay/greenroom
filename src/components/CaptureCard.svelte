<script lang="ts">
  import type { Capture } from "../lib/api";
  import { formatDuration, relativeTime } from "../lib/format";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";

  let { item, onopen }: { item: Capture; onopen: (item: Capture) => void } = $props();
  const duration = $derived(formatDuration(item.durationSeconds));
</script>

<button class="card" onclick={() => onopen(item)} title={item.titleName}>
  <div class="thumb">
    <Cover src={item.thumbnail} placeholder={item.kind === "clip" ? "film" : "image"} />
    <span class="badge">
      <Icon name={item.kind === "clip" ? "play" : "image"} size={12} stroke={2.6} />
      {duration ?? (item.kind === "clip" ? "Clip" : "Screenshot")}
    </span>
  </div>
  <div class="meta">
    <strong>{item.titleName}</strong>
    <span>{relativeTime(item.date)}</span>
  </div>
</button>

<style>
  .card {
    display: flex;
    flex-direction: column;
    width: 100%;
    padding: 0;
    border: 1px solid var(--line);
    border-radius: var(--radius);
    background: var(--surface);
    overflow: hidden;
    text-align: left;
    transition:
      transform 0.16s ease-out,
      box-shadow 0.16s,
      border-color 0.16s;
  }
  .card:hover,
  .card:focus-visible {
    transform: translateY(-4px) scale(1.02);
    box-shadow: 0 14px 30px rgba(0, 0, 0, 0.5);
    border-color: var(--green);
  }
  .card:focus-visible {
    outline: 3px solid var(--green-bright);
    outline-offset: 0;
  }
  .thumb {
    position: relative;
    aspect-ratio: 16 / 9;
  }
  .badge {
    position: absolute;
    left: 8px;
    bottom: 8px;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 3px 8px;
    border-radius: 7px;
    background: rgba(0, 0, 0, 0.65);
    font-size: 12px;
    font-weight: 700;
  }
  .meta {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 10px 12px 12px;
    min-width: 0;
  }
  strong {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .meta span {
    color: var(--muted);
    font-size: 12px;
  }
</style>
