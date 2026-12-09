<script lang="ts">
  import { onMount, tick } from "svelte";
  import CaptureCard from "../components/CaptureCard.svelte";
  import CaptureViewer from "../components/CaptureViewer.svelte";
  import Cover from "../components/Cover.svelte";
  import Icon from "../components/Icon.svelte";
  import {
    arrangeAchievements,
    progressText,
    rarityLabel,
    type AchievementFilter,
    type AchievementSort,
  } from "../lib/achievements";
  import { api, type Achievement, type Capture, type Game, type TitleDetail } from "../lib/api";
  import { captures } from "../lib/captures.svelte";
  import { formatDate, formatPlaytime, relativeTime } from "../lib/format";
  import { games } from "../lib/games.svelte";
  import { app } from "../lib/state.svelte";

  let { game, onclose }: { game: Game; onclose: () => void } = $props();

  let detail = $state<TitleDetail | null>(null);
  let achievements = $state<Achievement[]>([]);
  let achievementsLoading = $state(false);
  let achievementsError = $state("");
  let filter = $state<AchievementFilter>("all");
  let sort = $state<AchievementSort>("default");
  let showSecrets = $state(false);
  let viewing = $state<Capture | null>(null);
  let backButton = $state<HTMLButtonElement>();

  const minutes = $derived(games.playtime[game.titleId]);
  const gameCaptures = $derived(captures.forGame(game.titleId, game.name));
  const shown = $derived(arrangeAchievements(achievements, filter, sort));
  const unlockedCount = $derived(achievements.filter((a) => a.unlocked).length);

  async function loadAchievements() {
    if (!game.hasAchievements) return;
    achievementsLoading = true;
    achievementsError = "";
    try {
      achievements = await api.achievements(game.titleId);
    } catch (error) {
      achievementsError = "Couldn't load achievements.";
      app.fail(error);
    } finally {
      achievementsLoading = false;
    }
  }

  onMount(() => {
    void api.log(`game detail opened titleId=${game.titleId}`);
    captures.ensure();
    api
      .titleDetail(game.titleId)
      .then((d) => (detail = d))
      .catch((error) => void api.log(`title detail unavailable: ${String(error?.message ?? error)}`));
    void loadAchievements();
    void tick().then(() => backButton?.focus({ preventScroll: true }));
    const refresh = () => void loadAchievements();
    window.addEventListener("app:refresh", refresh);
    const unregister = app.registerBack(() => {
      onclose();
      return true;
    });
    return () => {
      window.removeEventListener("app:refresh", refresh);
      unregister();
    };
  });

  const hiddenSecret = (a: Achievement) => a.isSecret && !a.unlocked && !showSecrets;
  const describe = (a: Achievement) =>
    hiddenSecret(a)
      ? "Keep playing to reveal this secret achievement."
      : ((a.unlocked ? a.description : (a.lockedDescription ?? a.description)) ?? "");
</script>

<article class="detail">
  <header class="hero">
    <div class="backdrop">
      {#if game.hero}<Cover src={game.hero} />{:else}<Cover src={game.cover} />{/if}
    </div>
    <button class="btn back" bind:this={backButton} onclick={onclose} title="Back (Esc)">
      <Icon name="back" size={18} /> Games
    </button>
    <div class="hero-body">
      <div class="poster"><Cover src={game.cover} placeholder="games" /></div>
      <div class="title">
        <h1>{game.name}</h1>
        <div class="chips">
          {#each game.platforms as platform (platform)}<span class="chip">{platform}</span>{/each}
          {#if game.isGamePass}<span class="chip green">Game Pass</span>{/if}
          {#if game.completion === "completed"}<span class="chip gold">Completed</span>{/if}
        </div>
        {#if detail?.shortDescription ?? detail?.description}
          <p class="blurb">{detail?.shortDescription ?? detail?.description}</p>
        {/if}
      </div>
    </div>
  </header>

  <section class="stats">
    <div class="stat">
      <span class="label"><Icon name="clock" size={15} /> Time played</span>
      <b>{formatPlaytime(minutes) ?? (games.playtimeLoading ? "…" : "—")}</b>
    </div>
    <div class="stat">
      <span class="label"><Icon name="trophy" size={15} /> Gamerscore</span>
      <b class="gold">
        {game.hasAchievements
          ? `${game.achievements.currentGamerscore} / ${game.achievements.totalGamerscore}`
          : "—"}
      </b>
    </div>
    <div class="stat">
      <span class="label"><Icon name="check" size={15} /> Achievements</span>
      <b>{game.hasAchievements ? `${game.achievements.current} / ${game.achievements.total}` : "—"}</b>
      {#if game.hasAchievements}
        <div class="progress" class:done={game.completion === "completed"}>
          <span style:width={`${Math.round(game.progress * 100)}%`}></span>
        </div>
      {/if}
    </div>
    <div class="stat">
      <span class="label"><Icon name="games" size={15} /> Last played</span>
      <b>{game.lastPlayed ? relativeTime(game.lastPlayed) : "—"}</b>
    </div>
  </section>

  {#if detail && (detail.developerName || detail.publisherName || detail.releaseDate || detail.genres.length)}
    <dl class="facts">
      {#if detail.developerName}<div>
          <dt>Developer</dt>
          <dd>{detail.developerName}</dd>
        </div>{/if}
      {#if detail.publisherName}<div>
          <dt>Publisher</dt>
          <dd>{detail.publisherName}</dd>
        </div>{/if}
      {#if detail.releaseDate}<div>
          <dt>Released</dt>
          <dd>{formatDate(detail.releaseDate)}</dd>
        </div>{/if}
      {#if detail.genres.length}<div>
          <dt>Genres</dt>
          <dd>{detail.genres.join(", ")}</dd>
        </div>{/if}
    </dl>
  {/if}

  <section>
    <h2>Captures <span class="count">{captures.loaded ? gameCaptures.length : ""}</span></h2>
    {#if captures.loading && !captures.loaded}
      <p class="muted">Loading captures…</p>
    {:else if !gameCaptures.length}
      <p class="muted">No uploaded clips or screenshots for this game.</p>
    {:else}
      <div class="captures">
        {#each gameCaptures as item (item.id)}<CaptureCard {item} onopen={(c) => (viewing = c)} />{/each}
      </div>
    {/if}
  </section>

  {#if game.hasAchievements}
    <section>
      <div class="section-head">
        <h2>
          Achievements
          {#if achievements.length}<span class="count">{unlockedCount} / {achievements.length}</span>{/if}
        </h2>
        <div class="segmented" role="group" aria-label="Achievement filter">
          {#each [["all", "All"], ["unlocked", "Unlocked"], ["locked", "Locked"]] as [value, label] (value)}
            <button aria-pressed={filter === value} onclick={() => (filter = value as AchievementFilter)}>
              {label}
            </button>
          {/each}
        </div>
        <label class="sort">
          <Icon name="sort" size={16} />
          <select class="select" bind:value={sort} aria-label="Sort achievements">
            <option value="default">Default</option>
            <option value="unlockDate">Unlock date</option>
            <option value="rarity">Rarity</option>
            <option value="gamerscore">Gamerscore</option>
          </select>
        </label>
        {#if achievements.some((a) => a.isSecret && !a.unlocked)}
          <button class="btn" aria-pressed={showSecrets} onclick={() => (showSecrets = !showSecrets)}>
            <Icon name="lock" size={16} />
            {showSecrets ? "Hide secrets" : "Show secrets"}
          </button>
        {/if}
      </div>

      {#if achievementsLoading && !achievements.length}
        <div class="empty small"><div class="spinner"></div></div>
      {:else if achievementsError}
        <div class="empty small">
          <p>{achievementsError}</p>
          <button class="btn" onclick={loadAchievements}>Try again</button>
        </div>
      {:else if !shown.length}
        <p class="muted">Nothing here.</p>
      {:else}
        <ul class="achievements">
          {#each shown as a (a.id)}
            {@const rarity = rarityLabel(a)}
            {@const progress = progressText(a)}
            <li class:unlocked={a.unlocked} tabindex="-1">
              <div class="icon" class:locked={!a.unlocked}>
                {#if hiddenSecret(a)}
                  <div class="secret"><Icon name="lock" size={24} /></div>
                {:else}
                  <Cover src={a.icon} placeholder="trophy" />
                {/if}
              </div>
              <div class="text">
                <strong>{hiddenSecret(a) ? "Secret achievement" : a.name}</strong>
                <p>{describe(a)}</p>
                <div class="meta">
                  {#if a.unlocked && a.unlockDate}
                    <span class="ok">
                      <Icon name="check" size={13} stroke={3} />
                      {formatDate(a.unlockDate)}
                    </span>
                  {:else if progress}
                    <span>{progress}</span>
                  {:else if !a.unlocked}
                    <span><Icon name="lock" size={13} /> Locked</span>
                  {/if}
                  {#if rarity}<span class:rare={(a.rarity?.percentage ?? 100) < 10}>{rarity}</span>{/if}
                </div>
              </div>
              <span class="score">{a.gamerscore} G</span>
            </li>
          {/each}
        </ul>
      {/if}
    </section>
  {/if}
</article>

{#if viewing}
  <CaptureViewer item={viewing} onclose={() => (viewing = null)} />
{/if}

<style>
  .detail {
    padding-bottom: 48px;
  }
  .hero {
    position: relative;
    min-height: 300px;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    padding: 20px 32px 24px;
    overflow: hidden;
  }
  .backdrop {
    position: absolute;
    inset: 0;
    opacity: 0.55;
  }
  .backdrop::after {
    content: "";
    position: absolute;
    inset: 0;
    background:
      linear-gradient(180deg, rgba(17, 18, 20, 0.2), var(--bg) 96%),
      linear-gradient(90deg, rgba(17, 18, 20, 0.85), transparent 70%);
  }
  .back {
    position: relative;
    align-self: flex-start;
    background: rgba(0, 0, 0, 0.45);
    backdrop-filter: blur(8px);
  }
  .hero-body {
    position: relative;
    display: flex;
    align-items: flex-end;
    gap: 24px;
    margin-top: 24px;
  }
  .poster {
    position: relative;
    flex: none;
    width: 150px;
    aspect-ratio: 2 / 3;
    border-radius: var(--radius);
    overflow: hidden;
    box-shadow: 0 18px 40px rgba(0, 0, 0, 0.6);
    border: 1px solid rgba(255, 255, 255, 0.12);
  }
  .title {
    min-width: 0;
  }
  h1 {
    margin: 0 0 10px;
    font-size: 36px;
    font-weight: 800;
    letter-spacing: -0.02em;
    line-height: 1.1;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .chip.gold {
    background: rgba(255, 196, 0, 0.18);
    color: var(--gold);
  }
  .blurb {
    max-width: 720px;
    margin: 12px 0 0;
    color: var(--muted);
    display: -webkit-box;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .stats {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 12px;
    padding: 0 32px;
  }
  .stat {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 14px 16px;
    border-radius: var(--radius);
    background: var(--surface);
    border: 1px solid var(--line);
  }
  .label {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--muted);
    font-size: 13px;
  }
  .stat b {
    font-size: 20px;
    font-variant-numeric: tabular-nums;
  }
  .gold {
    color: var(--gold);
  }
  .facts {
    display: flex;
    flex-wrap: wrap;
    gap: 10px 32px;
    margin: 18px 32px 0;
  }
  .facts dt {
    color: var(--faint);
    font-size: 12px;
    text-transform: uppercase;
    letter-spacing: 0.06em;
  }
  .facts dd {
    margin: 2px 0 0;
    font-weight: 600;
  }
  section {
    padding: 0 32px;
  }
  h2 {
    margin: 28px 0 12px;
    font-size: 20px;
  }
  .count {
    margin-left: 6px;
    color: var(--muted);
    font-size: 15px;
    font-weight: 600;
  }
  .muted {
    color: var(--muted);
  }
  .captures {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    gap: 16px;
  }
  .section-head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    margin: 28px 0 12px;
  }
  .section-head h2 {
    flex: 1;
    margin: 0;
  }
  .sort {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--muted);
  }
  .empty.small {
    padding: 32px;
  }
  .achievements {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(420px, 1fr));
    gap: 10px;
  }
  .achievements li {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 10px 14px 10px 10px;
    border-radius: 12px;
    background: var(--surface);
    border: 1px solid var(--line);
    min-width: 0;
  }
  .achievements li.unlocked {
    border-color: rgba(63, 196, 63, 0.3);
    background: linear-gradient(90deg, rgba(16, 124, 16, 0.16), var(--surface) 60%);
  }
  .icon {
    position: relative;
    flex: none;
    width: 64px;
    height: 64px;
    border-radius: 10px;
    overflow: hidden;
  }
  .icon.locked {
    filter: grayscale(1) brightness(0.6);
  }
  .secret {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    background: var(--raised);
    color: var(--muted);
  }
  .text {
    flex: 1;
    min-width: 0;
  }
  .text strong {
    display: block;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .text p {
    margin: 2px 0 6px;
    color: var(--muted);
    font-size: 13px;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .meta {
    display: flex;
    gap: 12px;
    font-size: 12px;
    color: var(--faint);
  }
  .meta span {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  .meta .ok {
    color: var(--green-bright);
  }
  .meta .rare {
    color: var(--gold);
  }
  .score {
    flex: none;
    font-weight: 800;
    color: var(--gold);
    font-variant-numeric: tabular-nums;
  }
  @media (max-width: 1100px) {
    .stats {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }
</style>
