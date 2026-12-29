<script lang="ts">
  import type { Game } from "../lib/api";
  import { formatPlaytime, relativeTime } from "../lib/format";
  import { gamePassFullLabel, type GamePassBadge } from "../lib/games";
  import Cover from "./Cover.svelte";

  let {
    game,
    minutes,
    note,
    gpTier = null,
    onopen,
  }: {
    game: Game;
    minutes: number | undefined;
    /** Shown instead of when the game was last played. */
    note?: string;
    gpTier?: GamePassBadge | null;
    onopen: (game: Game) => void;
  } = $props();
</script>

<button class="row" data-title-id={game.titleId} onclick={() => onopen(game)}>
  <span class="art"><Cover src={game.square} placeholder="games" /></span>
  <span class="name">
    <strong>{game.name}</strong>
    <small>{game.platforms.join(" · ")}{gpTier ? ` · ${gamePassFullLabel(gpTier)}` : ""}</small>
  </span>
  <span class="time">{formatPlaytime(minutes) ?? "—"}</span>
  <span class="gs">
    {#if game.hasAchievements}
      {game.achievements.currentGamerscore}/{game.achievements.totalGamerscore} G
      <span class="progress" class:done={game.completion === "completed"}>
        <span style:width={`${Math.round(game.progress * 100)}%`}></span>
      </span>
    {:else}—{/if}
  </span>
  <span class="when">{note ?? relativeTime(game.lastPlayed)}</span>
</button>

<style>
  .row {
    display: grid;
    grid-template-columns: 56px minmax(0, 1fr) 90px 150px 120px;
    align-items: center;
    gap: 16px;
    width: 100%;
    padding: 8px 14px 8px 8px;
    border: 0;
    border-radius: var(--radius);
    background: transparent;
    text-align: left;
  }
  .row:hover {
    background: var(--surface);
  }
  .art {
    position: relative;
    width: 56px;
    height: 56px;
    border-radius: 2px;
    overflow: hidden;
  }
  .name {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  strong,
  small {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  small,
  .when {
    color: var(--muted);
    font-size: 12px;
  }
  .time,
  .gs {
    font-weight: 600;
    font-size: 13px;
    font-variant-numeric: tabular-nums;
  }
  .gs {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
</style>
