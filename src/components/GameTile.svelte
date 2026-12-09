<script lang="ts">
  import type { Game } from "../lib/api";
  import { formatPlaytime, relativeTime } from "../lib/format";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";

  let { game, minutes, onopen }: { game: Game; minutes: number | undefined; onopen: (game: Game) => void } =
    $props();
</script>

<button class="tile" data-title-id={game.titleId} onclick={() => onopen(game)} title={game.name}>
  <div class="art">
    <Cover src={game.cover} alt="" placeholder="games" />
    {#if game.completion === "completed"}
      <span class="seal" title="Completed"><Icon name="check" size={14} stroke={3} /></span>
    {:else if game.isGamePass}
      <span class="chip green pass">GAME PASS</span>
    {/if}
  </div>
  <div class="meta">
    <strong>{game.name}</strong>
    <div class="row">
      <span class="time"><Icon name="clock" size={13} /> {formatPlaytime(minutes) ?? "—"}</span>
      {#if game.hasAchievements}
        <span class="gs">{game.achievements.currentGamerscore}/{game.achievements.totalGamerscore} G</span>
      {/if}
    </div>
    {#if game.hasAchievements}
      <div class="progress" class:done={game.completion === "completed"}>
        <span style:width={`${Math.round(game.progress * 100)}%`}></span>
      </div>
    {/if}
    {#if game.lastPlayed}<span class="when">{relativeTime(game.lastPlayed)}</span>{/if}
  </div>
</button>

<style>
  .tile {
    position: relative;
    display: flex;
    flex-direction: column;
    width: 100%;
    min-width: 0;
    padding: 0;
    border: 1px solid var(--line);
    border-radius: var(--radius);
    background: var(--surface);
    overflow: hidden;
    text-align: left;
    /* Hover lift is a transform: the grid cell never changes size. */
    transition:
      transform 0.16s ease-out,
      box-shadow 0.16s,
      border-color 0.16s;
  }
  .tile:hover,
  .tile:focus-visible {
    transform: translateY(-5px) scale(1.025);
    box-shadow:
      0 16px 34px rgba(0, 0, 0, 0.55),
      0 0 0 1px var(--green);
    border-color: var(--green);
    z-index: 1;
  }
  .tile:focus-visible {
    outline: 3px solid var(--green-bright);
    outline-offset: 0;
    box-shadow:
      0 16px 34px rgba(0, 0, 0, 0.55),
      0 0 24px var(--green-glow);
  }
  .art {
    position: relative;
    aspect-ratio: 2 / 3;
    width: 100%;
    overflow: hidden;
  }
  .seal {
    position: absolute;
    top: 8px;
    right: 8px;
    width: 26px;
    height: 26px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--gold);
    color: #1d1500;
    box-shadow: 0 2px 8px rgba(0, 0, 0, 0.5);
  }
  .pass {
    position: absolute;
    top: 8px;
    right: 8px;
  }
  .meta {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px 11px 11px;
    min-width: 0;
  }
  strong {
    font-size: 14px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .row {
    display: flex;
    justify-content: space-between;
    gap: 6px;
    font-size: 12px;
    font-weight: 600;
    color: var(--muted);
  }
  .time {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  .gs {
    font-variant-numeric: tabular-nums;
  }
  .when {
    font-size: 11px;
    color: var(--faint);
  }
</style>
