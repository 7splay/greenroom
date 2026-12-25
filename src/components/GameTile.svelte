<script lang="ts">
  import type { Game } from "../lib/api";
  import { formatPlaytime, formatStoreMsrp, formatStorePrice, relativeTime } from "../lib/format";
  import { gamePassBadgeLabel, gamePassFullLabel, type GamePassBadge } from "../lib/games";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";

  let {
    game,
    minutes,
    added,
    gpTier = null,
    onopen,
  }: {
    game: Game;
    minutes: number | undefined;
    added?: string;
    gpTier?: GamePassBadge | null;
    onopen: (game: Game) => void;
  } = $props();

  const playtime = $derived(formatPlaytime(minutes));
  const playedCard = $derived(game.hasAchievements || !!game.lastPlayed || !!playtime);
</script>

<button class="tile" data-title-id={game.titleId} onclick={() => onopen(game)}>
  <div class="art">
    <Cover src={game.cover} alt="" placeholder="games" />
    {#if game.completion === "completed"}
      <span class="seal" aria-label="Completed"><Icon name="check" size={14} stroke={3} /></span>
    {/if}
  </div>
  <div class="meta">
    <strong>{game.name}</strong>
    <div class="row">
      <span class="time">
        {#if game.storePrice}
          <span class="price">{formatStorePrice(game.storePrice)}</span>
          {#if formatStoreMsrp(game.storePrice)}
            <span class="was">{formatStoreMsrp(game.storePrice)}</span>
          {/if}
        {:else}
          <Icon name="clock" size={13} /> {playtime ?? "—"}
        {/if}
        {#if game.storePrice && playtime}
          <span class="played-group">
            <span class="sep">·</span>
            <span class="played">{playtime}</span>
          </span>
        {/if}
      </span>
      {#if game.hasAchievements}
        <span class="gs">
          <span class="gs-values">
            {game.achievements.currentGamerscore}/{game.achievements.totalGamerscore}
          </span>
          <span class="gs-label">Gamerscore</span>
        </span>
      {:else if !playedCard && gpTier}
        <span class={`chip gp gp-${gpTier}`} aria-label={`Included with ${gamePassFullLabel(gpTier)}`}>
          {gamePassBadgeLabel(gpTier)}
        </span>
      {/if}
    </div>
    {#if game.hasAchievements}
      <div class="progress" class:done={game.completion === "completed"}>
        <span style:width={`${Math.round(game.progress * 100)}%`}></span>
      </div>
    {/if}
    {#if added || game.lastPlayed || (playedCard && gpTier)}
      <div class="foot">
        {#if added}<span class="when">{added}</span>{:else if game.lastPlayed}<span class="when">
            {relativeTime(game.lastPlayed)}
          </span>{/if}
        {#if playedCard && gpTier}
          <span class={`chip gp gp-${gpTier}`} aria-label={`Included with ${gamePassFullLabel(gpTier)}`}>
            {gamePassBadgeLabel(gpTier)}
          </span>
        {/if}
      </div>
    {/if}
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
    border: 0;
    border-radius: var(--radius);
    background: var(--surface);
    overflow: hidden;
    text-align: left;
    outline: 3px solid transparent;
    outline-offset: 0;
    transition: background 0.12s;
  }
  .tile:hover {
    background: var(--raised);
    outline-color: var(--line-strong);
  }
  .tile:focus-visible {
    background: var(--raised);
    outline-color: var(--green);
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
    border-radius: 2px;
    display: grid;
    place-items: center;
    background: var(--gold);
    color: #1d1500;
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
    align-items: flex-start;
    gap: 8px;
    font-size: 12px;
    font-weight: 600;
    color: var(--muted);
    container-type: inline-size;
  }
  .time {
    display: inline-flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 4px 6px;
    min-width: 0;
    flex: 1 1 auto;
  }
  .gp {
    flex: none;
    height: 18px;
    padding: 0 5px;
    font-size: 10px;
    text-transform: uppercase;
    letter-spacing: 0.03em;
  }
  .price {
    color: var(--text);
  }
  .was {
    color: var(--faint);
    font-weight: 600;
    text-decoration: line-through;
  }
  .played-group {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    white-space: nowrap;
  }
  .sep,
  .played {
    color: var(--muted);
  }
  .gs {
    flex: none;
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 1px;
    max-width: 46%;
    line-height: 1.2;
    text-align: right;
  }
  .gs-values {
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .gs-label {
    font-size: 10px;
    font-weight: 600;
    color: var(--faint);
    white-space: nowrap;
  }
  @container (min-width: 220px) {
    .gs-label {
      font-size: 0;
      line-height: 0;
    }
    .gs-label::after {
      content: "G";
      font-size: 12px;
      line-height: 1.2;
      color: var(--muted);
    }
  }
  .foot {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
  }
  .foot .gp {
    margin-left: auto;
  }
  .when {
    font-size: 11px;
    color: var(--faint);
  }
</style>
