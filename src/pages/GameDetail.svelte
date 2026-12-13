<script lang="ts">
  import { onMount, tick } from "svelte";
  import CaptureGrid from "../components/CaptureGrid.svelte";
  import Cover from "../components/Cover.svelte";
  import Icon from "../components/Icon.svelte";
  import {
    arrangeAchievements,
    progressText,
    rarityLabel,
    type AchievementFilter,
    type AchievementSort,
  } from "../lib/achievements";
  import {
    api,
    errorText,
    isCommandError,
    type Achievement,
    type Console,
    type Game,
    type TitleDetail,
  } from "../lib/api";
  import { captures } from "../lib/captures.svelte";
  import { formatDate, formatPlaytime, relativeTime } from "../lib/format";
  import { games } from "../lib/games.svelte";
  import { installPrompt, manageBlocked, pollOperation } from "../lib/remote";
  import { app } from "../lib/state.svelte";

  type Tab = "overview" | "achievements" | "captures";
  const PAGE = 50;

  let { game, onclose }: { game: Game; onclose: () => void } = $props();

  let tab = $state<Tab>("overview");
  let detail = $state<TitleDetail | null>(null);
  let achievements = $state<Achievement[]>([]);
  let achievementsLoading = $state(false);
  let achievementsError = $state("");
  let filter = $state<AchievementFilter>("all");
  let sort = $state<AchievementSort>("default");
  let search = $state("");
  let showSecrets = $state(false);
  let limit = $state(PAGE);
  let selecting = $state(false);
  let backButton = $state<HTMLButtonElement>();
  let consoles = $state<Console[]>([]);
  let consolesRequested = false;
  /** Console ids that already have this game installed. */
  let installedOn = $state<Set<string>>(new Set());
  let installedAppsLoaded = $state(false);
  let installStateLoading = $state(false);
  let installStateFailed = $state(false);
  let installing = $state<string | null>(null);
  let closed = false;

  const productId = $derived(detail?.productId ?? game.productId ?? null);
  // Consoles with remote features on; installs are queued even while they sleep.
  const targets = $derived(consoles.filter((c) => c.remoteManagementEnabled));
  const installTargets = $derived(targets.filter((c) => !installedOn.has(c.id)));

  $effect(() => {
    // Wait for the detail so "installed" is matched against a real product id, not null.
    const pid = productId;
    if (!pid || consolesRequested) return;
    consolesRequested = true;
    installStateLoading = true;
    api
      .listConsoles()
      .then(async (list) => {
        consoles = list;
        const checks = await Promise.all(
          list
            .filter((c) => c.remoteManagementEnabled)
            .map(async (target) => {
              try {
                const apps = await api.installedApps(target.id);
                return apps.some((item) => item.productId === pid) ? target.id : null;
              } catch (error) {
                void api.log(`installed games unavailable console=${target.id}: ${errorText(error)}`);
                return null;
              }
            }),
        );
        installedOn = new Set(checks.filter((id): id is string => id !== null));
        installedAppsLoaded = true;
      })
      .catch((error) => {
        installStateFailed = true;
        void api.log(`install targets unavailable: ${errorText(error)}`);
      })
      .finally(() => (installStateLoading = false));
  });

  async function install(target: Console) {
    if (!productId || installing || manageBlocked(target)) return;
    if (!(await app.confirm(installPrompt(game.name, target.name)))) return;
    installing = target.id;
    try {
      const sent = await api.installApp(target.id, productId);
      let status = { state: "pending" as "pending" | "succeeded" | "failed", message: null as string | null };
      if (sent.opId) {
        const opId = sent.opId;
        try {
          status = await pollOperation(() => api.remoteStatus(target.id, opId), {
            tries: 20,
            stopped: () => closed,
          });
        } catch (error) {
          if (isCommandError(error) && error.kind !== "message") throw error;
          void api.log(`install status unavailable: ${errorText(error)}`);
        }
      }
      if (status.state === "failed") {
        app.fail(status.message ?? `${target.name} couldn't queue the install.`);
      } else {
        app.notify(
          status.state === "succeeded"
            ? `${game.name} is queued on ${target.name}. Check My games & apps › Manage › Queue on the console.`
            : `Install sent to ${target.name}.`,
        );
      }
    } catch (error) {
      app.fail(error);
    } finally {
      installing = null;
    }
  }

  const minutes = $derived(games.playtime[game.titleId]);
  const gameCaptures = $derived(captures.forGame(game.titleId, game.name));
  const arranged = $derived(
    arrangeAchievements(achievements, filter, sort).filter((a) => {
      const q = search.trim().toLowerCase();
      return !q || (!hiddenSecret(a) && `${a.name} ${a.description ?? ""}`.toLowerCase().includes(q));
    }),
  );
  const shown = $derived(arranged.slice(0, limit));
  const unlockedCount = $derived(achievements.filter((a) => a.unlocked).length);
  const recent = $derived(
    achievements
      .filter((a) => a.unlocked && a.unlockDate)
      .sort((a, b) => (b.unlockDate ?? "").localeCompare(a.unlockDate ?? ""))
      .slice(0, 4),
  );

  $effect(() => {
    void [filter, sort, search, showSecrets];
    limit = PAGE;
  });

  $effect(() => {
    if (tab !== "captures" || !gameCaptures.length) selecting = false;
  });

  async function loadAchievements() {
    if (!game.hasAchievements || achievementsLoading) return;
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
    const refresh = () => {
      if (tab === "captures") void captures.refresh();
      else void loadAchievements();
    };
    window.addEventListener("app:refresh", refresh);
    const unregister = app.registerBack(() => {
      onclose();
      return true;
    });
    return () => {
      closed = true;
      window.removeEventListener("app:refresh", refresh);
      unregister();
    };
  });

  function hiddenSecret(a: Achievement) {
    return a.isSecret && !a.unlocked && !showSecrets;
  }
  const describe = (a: Achievement) =>
    hiddenSecret(a)
      ? "Secret achievement. Keep playing to reveal it."
      : ((a.unlocked ? a.description : (a.lockedDescription ?? a.description)) ?? "");

  const TABS: Array<[Tab, string]> = [
    ["overview", "Overview"],
    ["achievements", "Achievements"],
    ["captures", "Captures"],
  ];
  const tabCount = (t: Tab) =>
    t === "achievements"
      ? achievements.length
        ? `${unlockedCount}/${achievements.length}`
        : ""
      : t === "captures" && captures.loaded
        ? `${gameCaptures.length}`
        : "";
</script>

<article class="detail">
  {#if game.hero}
    <div class="banner"><Cover src={game.hero} /></div>
  {/if}

  <header class="head">
    <button class="btn ghost back" bind:this={backButton} onclick={onclose} title="Back (Esc)">
      <Icon name="back" size={18} /> Games
    </button>
    <div class="identity">
      <div class="poster"><Cover src={game.cover} placeholder="games" /></div>
      <div class="title">
        <h1>{game.name}</h1>
        <div class="chips">
          {#each game.platforms as platform (platform)}<span class="chip">{platform}</span>{/each}
          {#if game.isGamePass}<span class="chip green">Game Pass</span>{/if}
          {#if game.completion === "completed"}<span class="chip gold">Completed</span>{/if}
        </div>
        <dl class="quick">
          <div>
            <dt>Time played</dt>
            <dd>{formatPlaytime(minutes) ?? (games.playtimeLoading ? "…" : "—")}</dd>
          </div>
          <div>
            <dt>Gamerscore</dt>
            <dd>
              {game.hasAchievements
                ? `${game.achievements.currentGamerscore} / ${game.achievements.totalGamerscore}`
                : "—"}
            </dd>
          </div>
          <div>
            <dt>Achievements</dt>
            <dd>
              {game.hasAchievements ? `${game.achievements.current} / ${game.achievements.total}` : "—"}
            </dd>
          </div>
          <div>
            <dt>Last played</dt>
            <dd>{game.lastPlayed ? relativeTime(game.lastPlayed) : "—"}</dd>
          </div>
        </dl>
        {#if productId && installStateLoading}
          <div class="install" aria-label="Checking console install status">
            <div class="spinner small"></div>
          </div>
        {:else if productId && installedAppsLoaded && installTargets.length}
          <div class="install">
            {#each installTargets as target (target.id)}
              <button
                class="btn"
                title={manageBlocked(target) ?? undefined}
                disabled={!!installing || !!manageBlocked(target)}
                onclick={() => install(target)}
              >
                {#if installing === target.id}
                  <span class="spinner small"></span>
                {:else}
                  <Icon name="download" size={16} />
                {/if}
                Install on {target.name}
              </button>
            {/each}
          </div>
        {:else if productId && installStateFailed}
          <div class="install">
            <span class="fine">Install status unavailable</span>
          </div>
        {/if}
      </div>
    </div>
  </header>

  <div class="tabs" role="tablist" aria-label="Game sections">
    {#each TABS as [value, label] (value)}
      {#if value !== "achievements" || game.hasAchievements}
        <button role="tab" aria-selected={tab === value} onclick={() => (tab = value)}>
          {label}{#if tabCount(value)}<span class="count">{tabCount(value)}</span>{/if}
        </button>
      {/if}
    {/each}
  </div>

  <div class="panel" role="tabpanel">
    {#if tab === "overview"}
      <div class="overview">
        <div class="main">
          {#if game.hasAchievements}
            <h2>Progress</h2>
            <div class="progress big" class:done={game.completion === "completed"}>
              <span style:width={`${Math.round(game.progress * 100)}%`}></span>
            </div>
            <p class="muted">{Math.round(game.progress * 100)}% complete</p>
            {#if recent.length}
              <h2>Recently unlocked</h2>
              <ul class="achievements">
                {#each recent as a (a.id)}
                  <li class="unlocked">
                    <div class="icon"><Cover src={a.icon} placeholder="trophy" /></div>
                    <div class="text">
                      <strong>{a.name}</strong>
                      <span class="sub">{a.unlockDate ? formatDate(a.unlockDate) : ""}</span>
                    </div>
                    <span class="score">{a.gamerscore} G</span>
                  </li>
                {/each}
              </ul>
              <button class="btn" onclick={() => (tab = "achievements")}>All achievements</button>
            {/if}
          {/if}
          {#if detail?.shortDescription ?? detail?.description}
            <h2>About</h2>
            <p class="blurb">{detail?.shortDescription ?? detail?.description}</p>
          {/if}
        </div>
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
      </div>
    {:else if tab === "achievements"}
      <div class="toolbar">
        <div class="segmented" role="group" aria-label="Achievement filter">
          {#each [["all", "All"], ["unlocked", "Unlocked"], ["locked", "Locked"]] as [value, label] (value)}
            <button aria-pressed={filter === value} onclick={() => (filter = value as AchievementFilter)}>
              {label}
            </button>
          {/each}
        </div>
        <label class="field">
          <Icon name="sort" size={16} />
          <select class="select" bind:value={sort} aria-label="Sort achievements">
            <option value="default">Default</option>
            <option value="unlockDate">Unlock date</option>
            <option value="rarity">Rarity</option>
            <option value="gamerscore">Gamerscore</option>
          </select>
        </label>
        <label class="find">
          <Icon name="search" size={16} />
          <input bind:value={search} type="search" placeholder="Find" aria-label="Find achievement" />
        </label>
        {#if achievements.some((a) => a.isSecret && !a.unlocked)}
          <button class="btn ghost" aria-pressed={showSecrets} onclick={() => (showSecrets = !showSecrets)}>
            <Icon name="lock" size={16} />
            {showSecrets ? "Hide secrets" : "Show secrets"}
          </button>
        {/if}
        <span class="total">{arranged.length} shown</span>
      </div>

      {#if achievementsLoading && !achievements.length}
        <div class="empty small"><div class="spinner"></div></div>
      {:else if achievementsError && !achievements.length}
        <div class="empty small">
          <p>{achievementsError}</p>
          <button class="btn" onclick={loadAchievements}>Try again</button>
        </div>
      {:else if !shown.length}
        <p class="muted">Nothing here.</p>
      {:else}
        <ul class="achievements grid">
          {#each shown as a (a.id)}
            {@const rarity = rarityLabel(a)}
            {@const progress = progressText(a)}
            <li class:unlocked={a.unlocked} tabindex="-1">
              <div class="icon" class:locked={!a.unlocked}>
                {#if hiddenSecret(a)}
                  <div class="secret"><Icon name="lock" size={20} /></div>
                {:else}
                  <Cover src={a.icon} placeholder="trophy" />
                {/if}
              </div>
              <div class="text">
                <strong>{hiddenSecret(a) ? "Secret achievement" : a.name}</strong>
                <p title={describe(a)}>{describe(a)}</p>
                <span class="sub">
                  {#if a.unlocked && a.unlockDate}
                    <span class="ok">
                      <Icon name="check" size={12} stroke={3} />
                      {formatDate(a.unlockDate)}
                    </span>
                  {:else if progress}
                    {progress}
                  {:else if !a.unlocked}
                    Locked
                  {/if}
                  {#if rarity}<span class:rare={(a.rarity?.percentage ?? 100) < 10}> · {rarity}</span>{/if}
                </span>
              </div>
              <span class="score">{a.gamerscore} G</span>
            </li>
          {/each}
        </ul>
        {#if shown.length < arranged.length}
          <div class="more">
            <button class="btn" onclick={() => (limit += PAGE)}>
              Show more ({arranged.length - shown.length})
            </button>
          </div>
        {/if}
      {/if}
    {:else}
      <div class="toolbar">
        <button
          class="btn"
          aria-pressed={selecting}
          disabled={!gameCaptures.length}
          onclick={() => (selecting = !selecting)}
        >
          <Icon name="select" size={17} /> Select
        </button>
        {#if captures.hasMore && captures.loaded}
          <span class="total">More captures may load with Load more.</span>
        {/if}
      </div>
      {#if captures.loading && !captures.loaded}
        <div class="empty small"><div class="spinner"></div></div>
      {:else if !gameCaptures.length && !captures.hasMore}
        <p class="muted">No uploaded clips or screenshots for this game.</p>
      {:else if !gameCaptures.length}
        <p class="muted">None of the loaded captures are from this game yet.</p>
        <div class="bleed">
          <CaptureGrid items={[]} bind:selecting min={220} />
        </div>
      {:else}
        <div class="bleed">
          <CaptureGrid items={gameCaptures} bind:selecting min={220} />
        </div>
      {/if}
    {/if}
  </div>
</article>

<style>
  .detail {
    position: relative;
    padding-bottom: 48px;
  }
  .banner {
    position: relative;
    height: 180px;
    overflow: hidden;
    background: var(--surface);
  }
  .head {
    padding: 16px var(--gutter) 0;
  }
  .back {
    margin-left: -12px;
    margin-bottom: 12px;
  }
  .identity {
    display: flex;
    gap: 24px;
    align-items: flex-end;
  }
  .banner + .head .identity {
    margin-top: -96px;
  }
  .banner + .head .back {
    position: absolute;
    top: 12px;
    left: calc(var(--gutter) - 12px);
    margin: 0;
    z-index: 1;
    background: var(--bg);
  }
  .poster {
    position: relative;
    flex: none;
    width: 128px;
    aspect-ratio: 2 / 3;
    border-radius: var(--radius);
    overflow: hidden;
    background: var(--surface);
    border: 4px solid var(--bg);
  }
  .title {
    position: relative;
    min-width: 0;
    flex: 1;
    padding-bottom: 4px;
  }
  h1 {
    margin: 0 0 8px;
    font-size: 30px;
    font-weight: 600;
    line-height: 1.15;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-bottom: 14px;
  }
  .quick {
    display: flex;
    flex-wrap: wrap;
    gap: 8px 32px;
    margin: 0;
  }
  .quick dt,
  .facts dt {
    font-size: 12px;
    color: var(--muted);
  }
  .quick dd,
  .facts dd {
    margin: 2px 0 0;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .install {
    position: absolute;
    top: 0;
    right: 0;
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .fine {
    color: var(--muted);
    font-size: 12px;
  }
  .spinner.small {
    width: 16px;
    height: 16px;
    border-width: 2px;
  }
  .tabs {
    margin: 20px var(--gutter) 0;
  }
  .panel {
    padding: 20px var(--gutter) 0;
  }
  .bleed {
    margin: 0 calc(-1 * var(--gutter));
  }
  .overview {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 260px;
    gap: 40px;
    max-width: 1100px;
  }
  .overview h2 {
    font-size: 16px;
    margin: 0 0 10px;
  }
  .overview h2:not(:first-child) {
    margin-top: 24px;
  }
  .progress.big {
    height: 6px;
  }
  .blurb {
    margin: 0;
    color: var(--muted);
    line-height: 1.55;
    max-width: 70ch;
  }
  .facts {
    display: flex;
    flex-direction: column;
    gap: 14px;
    margin: 0;
    padding: 16px;
    border-radius: var(--radius);
    background: var(--surface);
    align-self: start;
  }
  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    margin-bottom: 16px;
  }
  .field,
  .find {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--muted);
  }
  .find {
    height: 36px;
    padding: 0 10px;
    border-radius: var(--radius);
    background: var(--raised);
  }
  .find input {
    width: 140px;
    border: 0;
    background: transparent;
    color: var(--text);
    font: inherit;
  }
  .total {
    margin-left: auto;
    color: var(--faint);
    font-size: 13px;
  }
  .achievements {
    list-style: none;
    margin: 0 0 16px;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .achievements.grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(420px, 1fr));
    gap: 4px;
  }
  .achievements li {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
    padding: 8px 12px 8px 8px;
    border-radius: var(--radius);
    background: var(--surface);
    border-left: 3px solid transparent;
  }
  .achievements li.unlocked {
    border-left-color: var(--green);
  }
  .icon {
    position: relative;
    flex: none;
    width: 48px;
    height: 48px;
    border-radius: 2px;
    overflow: hidden;
    background: var(--raised);
  }
  .icon.locked {
    opacity: 0.45;
  }
  .secret {
    width: 100%;
    height: 100%;
    display: grid;
    place-items: center;
    color: var(--faint);
  }
  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .text strong,
  .text p {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .text strong {
    font-size: 14px;
    font-weight: 600;
  }
  .text p {
    margin: 0;
    font-size: 13px;
    color: var(--muted);
  }
  .sub {
    font-size: 12px;
    color: var(--faint);
  }
  .ok {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    color: var(--green-bright);
  }
  .rare {
    color: var(--gold);
  }
  .score {
    flex: none;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    color: var(--muted);
  }
  .unlocked .score {
    color: var(--text);
  }
  .muted {
    color: var(--muted);
  }
  @media (max-width: 900px) {
    .overview {
      grid-template-columns: 1fr;
    }
  }
  @media (max-width: 700px) {
    .install {
      position: static;
      margin-top: 12px;
    }
  }
</style>
