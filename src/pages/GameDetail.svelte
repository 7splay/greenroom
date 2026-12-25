<script lang="ts">
  import { installDrive, storageBaseline } from "../lib/downloads";
  import { sticky } from "../lib/sticky";
  import { autoRefresh } from "../lib/auto-refresh";
  import { onMount, tick, untrack } from "svelte";
  import { SvelteMap, SvelteSet } from "svelte/reactivity";
  import CaptureGrid from "../components/CaptureGrid.svelte";
  import Cover from "../components/Cover.svelte";
  import Icon from "../components/Icon.svelte";
  import {
    achievementDescription,
    arrangeAchievements,
    isSecretHidden,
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
    type InstalledApp,
    type InstallEvent,
    type TitleDetail,
  } from "../lib/api";
  import { captures } from "../lib/captures.svelte";
  import { remainingTime, sampleDownload, type DownloadSample } from "../lib/downloads";
  import {
    formatBytes,
    formatDate,
    formatPlaytime,
    formatStoreMsrp,
    formatStorePrice,
    relativeTime,
  } from "../lib/format";
  import { gamePassFullLabel } from "../lib/games";
  import { games } from "../lib/games.svelte";
  import {
    cancelInstallPrompt,
    consoleInstallState,
    findPendingInstall,
    forgetPendingInstall,
    installButtonText,
    installKey,
    installPollDelay,
    installPrompt,
    installStatusText,
    manageBlocked,
    pollOperation,
    uninstallPrompt,
    type PendingInstall,
  } from "../lib/remote";
  import { app } from "../lib/state.svelte";

  type Tab = "overview" | "achievements" | "captures";
  const PAGE = 50;

  let {
    game: selected,
    onclose,
    onrandom,
    picking = false,
  }: {
    game: Game;
    onclose: () => void;
    onrandom?: () => void;
    picking?: boolean;
  } = $props();
  // Games keys this component by title. Late command callbacks must never read
  // a parent selection that has already been cleared or switched to another game.
  const game = untrack(() => selected);
  const samples = new SvelteMap<string, DownloadSample>();
  let catalog = $state.raw<Game | null>(null);

  let tab = $state<Tab>("overview");
  let detail = $state<TitleDetail | null>(null);
  let detailLoaded = $state(false);
  let achievements = $state<Achievement[]>([]);
  let achievementsLoading = $state(false);
  let achievementsError = $state("");
  let filter = $state<AchievementFilter>("all");
  let sort = $state<AchievementSort>("default");
  let search = $state("");
  const revealedSecrets = new SvelteSet<string>();
  let limit = $state(PAGE);
  let selecting = $state(false);
  let backButton = $state<HTMLButtonElement>();
  let nextButton = $state<HTMLButtonElement>();
  let consoles = $state<Console[]>([]);
  let consolesLoadedAt = 0;
  let consolesRequested = $state(false);
  /** Installed entry per console id when this game is already installed there. */
  let installedOn = $state<Record<string, InstalledApp>>({});
  /** Active download event per console id for this game. */
  let activeDownloads = $state<Record<string, InstallEvent>>({});
  // Offer Install only after both Xbox lookups establish that the game is absent.
  const availableOn = new SvelteSet<string>();
  const pending = games.pendingInstalls;
  const refreshing = new SvelteMap<string, symbol>();
  let installedAppsLoaded = $state(false);
  let installStateLoading = $state(false);
  let installStateFailed = $state(false);
  let installing = $state<string | null>(null);
  let removing = $state<string | null>(null);
  let closed = false;

  const productId = $derived(detail?.productId ?? game.productId ?? null);
  const canInstallOnConsole = $derived(
    game.platforms.length === 0 || game.platforms.some((p) => p.startsWith("Xbox")),
  );
  const packageInfo = $derived(productId === game.productId ? (catalog ?? game) : catalog);
  const estimatedSize = $derived(formatBytes(packageInfo?.consoleInstallBytes));
  const downloadSize = $derived(formatBytes(packageInfo?.consoleDownloadBytes));

  $effect(() => {
    const pid = productId;
    if (!detailLoaded || !pid || !canInstallOnConsole) return;
    if (pid === game.productId && (game.consoleInstallBytes || game.consoleDownloadBytes)) return;
    let stale = false;
    api
      .gamePassProducts([pid])
      .then(([product]) => {
        if (!stale && product?.productId === pid) catalog = product;
      })
      .catch(() => {
        // Package metadata is optional. Console inventory still supplies actual usage.
      });
    return () => {
      stale = true;
    };
  });

  // Consoles with remote features on; installs/uninstalls work even while they sleep.
  const targets = $derived(consoles.filter((c) => c.remoteManagementEnabled));

  const downloads = $derived.by(() => {
    const byConsole = { ...activeDownloads };
    for (const target of targets) {
      const entry = findPendingInstall(pending, target.id, { productId, titleId: game.titleId });
      if (entry && !byConsole[target.id]) byConsole[target.id] = entry[1].event;
    }
    return byConsole;
  });

  async function refreshInstallStateForTarget(target: Console, pid: string) {
    const id = target.id;
    if (closed || refreshing.has(id) || installing === id || removing === id) return;
    const run = Symbol();
    refreshing.set(id, run);
    const identity = { productId: pid, titleId: game.titleId };
    const entry = findPendingInstall(pending, id, identity);
    const sent = entry?.[1];
    try {
      const [apps, events] = await Promise.all([
        api.installedApps(id).catch((error) => {
          void api.log(`installed games unavailable console=${id}: ${errorText(error)}`);
          return null;
        }),
        api.installEvents(id).catch((error) => {
          void api.log(`install events unavailable console=${id}: ${errorText(error)}`);
          return null;
        }),
      ]);
      if (
        closed ||
        refreshing.get(id) !== run ||
        installing === id ||
        removing === id ||
        findPendingInstall(pending, id, identity)?.[1] !== sent
      ) {
        return;
      }

      const state = consoleInstallState(pid, game.titleId, apps, events, sent, Date.now());
      if (state?.kind === "available" && apps && events) availableOn.add(id);
      else availableOn.delete(id);
      const sample =
        state?.kind === "active" ? sampleDownload(state.event, samples.get(id), Date.now()) : undefined;
      if (sample) samples.set(id, sample);
      else samples.delete(id);
      if (!state) return;
      if (state.kind === "active") {
        delete installedOn[id];
        activeDownloads[id] = state.event;
        return;
      }
      delete activeDownloads[id];
      if (state.kind === "pending") return;
      forgetPendingInstall(pending, entry);
      if (state.kind === "installed") {
        installedOn[id] = state.app;
        if (sent && games.installedLoaded) void games.refreshInstalled();
      } else {
        delete installedOn[id];
      }
    } finally {
      if (refreshing.get(id) === run) refreshing.delete(id);
    }
  }

  $effect(() => {
    // Wait for the detail so "installed" is matched against a real product id, not null.
    const pid = productId;
    if (!detailLoaded || !pid || !canInstallOnConsole || consolesRequested) return;
    consolesRequested = true;
    installStateFailed = false;
    installStateLoading = true;
    api
      .listConsoles()
      .then(async (list) => {
        if (closed) return;
        consoles = list;
        consolesLoadedAt = Date.now();
        await Promise.all(
          list
            .filter((target) => target.remoteManagementEnabled)
            .map((target) => refreshInstallStateForTarget(target, pid)),
        );
        if (closed) return;
        installedAppsLoaded = true;
      })
      .catch((error) => {
        installStateFailed = true;
        void api.log(`install targets unavailable: ${errorText(error)}`);
      })
      .finally(() => (installStateLoading = false));
  });

  $effect(() => {
    const pid = productId;
    const events = Object.values(downloads);
    if (!pid || !events.length) return;
    const downloading = targets.filter((target) => downloads[target.id]);
    const timer = setInterval(() => {
      if (closed) return;
      for (const target of downloading) void refreshInstallStateForTarget(target, pid);
    }, installPollDelay(events));
    return () => clearInterval(timer);
  });

  async function install(target: Console) {
    const pid = productId;
    const canSubmit = () =>
      !closed &&
      !installing &&
      !removing &&
      !refreshing.has(target.id) &&
      !manageBlocked(target) &&
      availableOn.has(target.id) &&
      !downloads[target.id] &&
      !installedOn[target.id];
    if (!pid || !canSubmit()) return;
    if (!(await app.confirm(installPrompt(game.name, target.name)))) return;
    if (!canSubmit()) return;
    if (findPendingInstall(pending, target.id, { productId: pid, titleId: game.titleId })) return;
    const key = installKey(target.id, pid);
    installing = target.id;
    availableOn.delete(target.id);
    const at = Date.now();
    const event: InstallEvent = {
      eventType: "InstallStarted",
      eventTime: new Date(at).toISOString(),
      productId: pid,
      instanceId: null,
      titleId: game.titleId,
      name: game.name,
      totalBytes: null,
      streamedBytes: null,
      readyToPlayBytes: null,
      transferState: "Sending install",
      progress: null,
    };
    let submission: PendingInstall = { at, event, sending: true };
    pending.set(key, submission);
    // Keep a pre-install report across navigation, without replacing an active reservation.
    const report = storageBaseline(
      undefined,
      installDrive(target.storage),
      undefined,
      consolesLoadedAt || Date.now(),
    );
    if (report && !games.storageReports.get(target.id)?.transfer) games.storageReports.set(target.id, report);
    try {
      const sent = await api.installApp(target.id, pid);
      submission = { at, event: { ...event, transferState: "Install sent" } };
      pending.set(key, submission);
      let status = { state: "pending" as "pending" | "succeeded" | "failed", message: null as string | null };
      if (sent.opId) {
        const opId = sent.opId;
        try {
          status = await pollOperation(() => api.remoteStatus(target.id, opId), {
            tries: 20,
            stopped: () => games.pendingInstalls !== pending || pending.get(key) !== submission,
          });
        } catch (error) {
          if (isCommandError(error) && error.kind !== "message") throw error;
          void api.log(`install status unavailable: ${errorText(error)}`);
        }
      }
      if (status.state === "failed") {
        if (pending.get(key) === submission) pending.delete(key);
        app.fail(status.message ?? `${target.name} couldn't queue the install.`);
      } else {
        if (closed || pending.get(key) !== submission) return;
        app.notify(
          status.state === "succeeded"
            ? `${game.name} is queued on ${target.name}.`
            : `Install sent to ${target.name}.`,
        );
      }
    } catch (error) {
      if (submission.sending) forgetPendingInstall(pending, [key, submission]);
      if (games.pendingInstalls === pending) app.fail(error);
    } finally {
      installing = null;
      if (!closed) void refreshInstallStateForTarget(target, pid);
    }
  }

  async function removeFromConsole(target: Console, instanceId: string, mode: "cancel" | "uninstall") {
    if (!instanceId || installing || removing || manageBlocked(target)) return;
    const installed = installedOn[target.id];
    const prompt =
      mode === "cancel"
        ? cancelInstallPrompt(game.name, target.name)
        : uninstallPrompt({ name: game.name, sizeBytes: installed?.sizeBytes ?? null }, target.name);
    if (!(await app.confirm(prompt))) return;
    if (closed || installing || removing) return;
    const entry = findPendingInstall(pending, target.id, { productId, titleId: game.titleId });
    removing = target.id;
    refreshing.delete(target.id);
    try {
      const sent = await api.uninstallApp(target.id, instanceId);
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
          void api.log(`uninstall status unavailable: ${errorText(error)}`);
        }
      }
      if (status.state === "failed") {
        app.fail(
          status.message ??
            (mode === "cancel"
              ? `${target.name} couldn't cancel the download.`
              : `${target.name} couldn't uninstall ${game.name}.`),
        );
      } else {
        if (status.state === "succeeded") forgetPendingInstall(pending, entry);
        if (activeDownloads[target.id]) {
          const next = { ...activeDownloads };
          delete next[target.id];
          activeDownloads = next;
        }
        if (installedOn[target.id]) {
          const next = { ...installedOn };
          delete next[target.id];
          installedOn = next;
        }
        app.notify(
          mode === "cancel"
            ? status.state === "succeeded"
              ? `Canceled ${game.name} download on ${target.name}.`
              : `Cancel sent to ${target.name}.`
            : status.state === "succeeded"
              ? `Uninstalled ${game.name} from ${target.name}.`
              : `Uninstall sent to ${target.name}.`,
        );
      }
    } catch (error) {
      app.fail(error);
    } finally {
      removing = null;
    }
  }

  function openStore() {
    if (!productId) return;
    api.openStorePage(productId).catch(app.fail.bind(app));
  }

  const minutes = $derived(games.playtime[game.titleId]);
  const gpTier = $derived(games.gamePassTier(game));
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

  const lockedSecrets = $derived(achievements.filter((a) => a.isSecret && !a.unlocked));
  const allSecretsRevealed = $derived(
    lockedSecrets.length > 0 && lockedSecrets.every((a) => revealedSecrets.has(a.id)),
  );

  $effect(() => {
    void [filter, sort, search];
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
      .catch((error) => void api.log(`title detail unavailable: ${errorText(error)}`))
      .finally(() => (detailLoaded = true));
    void loadAchievements();
    void tick().then(() => (nextButton ?? backButton)?.focus({ preventScroll: true }));
    const refresh = () => {
      if (installStateFailed) consolesRequested = false;
      if (productId && installedAppsLoaded) {
        for (const target of targets) void refreshInstallStateForTarget(target, productId);
      }
      if (tab === "captures") void captures.refresh();
      else void loadAchievements();
    };
    const stop = autoRefresh(30_000, () => {
      if (tab === "captures" && !selecting && !captures.loading) void captures.refresh(true);
      if (tab === "achievements") void loadAchievements();
      if (installStateFailed) consolesRequested = false;
      if (tab === "overview" && productId && installedAppsLoaded) {
        for (const target of targets) {
          if (!downloads[target.id]) void refreshInstallStateForTarget(target, productId);
        }
      }
    });
    window.addEventListener("app:refresh", refresh);
    const unregister = app.registerBack(() => {
      onclose();
      return true;
    });
    return () => {
      stop();
      closed = true;
      window.removeEventListener("app:refresh", refresh);
      unregister();
    };
  });

  function hiddenSecret(a: Achievement) {
    return isSecretHidden(a, revealedSecrets);
  }
  const describe = (a: Achievement) => achievementDescription(a, hiddenSecret(a));

  function toggleSecret(id: string) {
    if (revealedSecrets.has(id)) revealedSecrets.delete(id);
    else revealedSecrets.add(id);
  }

  function toggleAllSecrets() {
    if (allSecretsRevealed) {
      revealedSecrets.clear();
    } else {
      for (const a of lockedSecrets) revealedSecrets.add(a.id);
    }
  }

  const achievementTotal = $derived(game.achievements.total || achievements.length);
  const achievementCurrent = $derived(achievements.length ? unlockedCount : game.achievements.current);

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
    <div class="detail-nav">
      <button class="btn ghost" bind:this={backButton} onclick={onclose} title="Back (Esc)">
        <Icon name="back" size={18} /> Games
      </button>
      {#if onrandom}
        <button
          class="btn"
          bind:this={nextButton}
          onclick={onrandom}
          disabled={picking || !!installing || !!removing}
          aria-busy={picking}
        >
          <Icon name="shuffle" size={17} />
          {picking ? "Picking…" : "Pick another"}
        </button>
      {/if}
    </div>
    <div class="identity">
      <div class="poster"><Cover src={game.cover} placeholder="games" /></div>
      <div class="title">
        <h1>{game.name}</h1>
        <div class="chips">
          {#each game.platforms as platform (platform)}<span class="chip">{platform}</span>{/each}
          {#if gpTier}<span class={`chip gp-${gpTier}`}>{gamePassFullLabel(gpTier)}</span>{/if}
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
              {game.hasAchievements
                ? achievementTotal > 0
                  ? `${achievementCurrent} / ${achievementTotal}`
                  : `${achievementCurrent}`
                : "—"}
            </dd>
          </div>
          <div>
            <dt>Last played</dt>
            <dd>{game.lastPlayed ? relativeTime(game.lastPlayed) : "—"}</dd>
          </div>
          {#if canInstallOnConsole && (estimatedSize || downloadSize)}
            <div>
              <dt>{estimatedSize ? "Estimated install size" : "Estimated download"}</dt>
              <dd>Up to {estimatedSize ?? downloadSize}</dd>
            </div>
          {/if}
          {#if game.storePrice}
            <div>
              <dt>Store price</dt>
              <dd>
                {formatStorePrice(game.storePrice)}
                {#if formatStoreMsrp(game.storePrice)}
                  <span class="was">{formatStoreMsrp(game.storePrice)}</span>
                {/if}
              </dd>
            </div>
          {/if}
        </dl>
        {#if productId}
          <div class="install">
            <button class="btn" onclick={openStore} title="Open in Microsoft Store">
              <Icon name="external" size={16} /> Microsoft Store
            </button>
            {#if canInstallOnConsole}
              {#if !detailLoaded || installStateLoading}
                <div class="spinner small" aria-label="Checking console install status"></div>
              {:else if installedAppsLoaded && targets.length}
                {#each targets as target (target.id)}
                  {@const active = downloads[target.id]}
                  {@const installed = installedOn[target.id]}
                  {@const eta = remainingTime(samples.get(target.id))}
                  {@const used = formatBytes(installed?.sizeBytes)}
                  {#if active}
                    <div class="install-group">
                      <span class="install-status" title={installStatusText(active)}>
                        <Icon name="download" size={16} />
                        <span>
                          {installButtonText(active, target.name)}{#if eta}<small>{eta}</small>{/if}
                        </span>
                        {#if active.progress != null}
                          <span
                            class="install-bar"
                            style:width={`${Math.round(Math.max(0, Math.min(1, active.progress)) * 100)}%`}
                          ></span>
                        {/if}
                      </span>
                      {#if active.instanceId}
                        <button
                          class="btn icon-only"
                          title={manageBlocked(target) ?? `Cancel download on ${target.name}`}
                          aria-label={`Cancel download on ${target.name}`}
                          disabled={picking || !!installing || !!removing || !!manageBlocked(target)}
                          onclick={() => removeFromConsole(target, active.instanceId!, "cancel")}
                        >
                          {#if removing === target.id}
                            <span class="spinner small"></span>
                          {:else}
                            <Icon name="close" size={16} />
                          {/if}
                        </button>
                      {/if}
                    </div>
                  {:else if installed}
                    {#if installed.instanceId}
                      <button
                        class="btn"
                        title={manageBlocked(target) ?? `Uninstall from ${target.name}`}
                        disabled={picking || !!installing || !!removing || !!manageBlocked(target)}
                        onclick={() => removeFromConsole(target, installed.instanceId!, "uninstall")}
                      >
                        {#if removing === target.id}
                          <span class="spinner small"></span>
                        {:else}
                          <Icon name="trash" size={16} />
                        {/if}
                        Uninstall from {target.name}{#if used}
                          · {used}{/if}
                      </button>
                    {:else}
                      <span class="install-status">
                        Installed on {target.name}{#if used}
                          · {used}{/if}
                      </span>
                    {/if}
                  {:else if !availableOn.has(target.id)}
                    <button
                      class="btn"
                      title={`Install status unavailable on ${target.name}`}
                      disabled={refreshing.has(target.id) ||
                        installing === target.id ||
                        removing === target.id}
                      onclick={() => productId && refreshInstallStateForTarget(target, productId)}
                    >
                      {#if refreshing.has(target.id)}
                        <span class="spinner small"></span>
                        Checking {target.name}…
                      {:else}
                        Retry install check on {target.name}
                      {/if}
                    </button>
                  {:else}
                    <button
                      class="btn"
                      title={manageBlocked(target) ?? undefined}
                      disabled={picking ||
                        !!installing ||
                        !!removing ||
                        refreshing.has(target.id) ||
                        !!manageBlocked(target)}
                      onclick={() => install(target)}
                    >
                      {#if installing === target.id}
                        <span class="spinner small"></span>
                      {:else}
                        <Icon name="download" size={16} />
                      {/if}
                      Install on {target.name}
                    </button>
                  {/if}
                {/each}
              {:else if installStateFailed}
                <span class="fine">Install status unavailable</span>
              {/if}
            {/if}
          </div>
        {/if}
      </div>
    </div>
  </header>

  <div class="tabs" role="tablist" aria-label="Game sections">
    {#each TABS as [value, label] (value)}
      {#if value !== "achievements" || game.hasAchievements}
        <button
          role="tab"
          aria-selected={tab === value}
          onclick={() => {
            if (tab === value) return;
            tab = value;
            if (value === "captures") void captures.refresh();
            if (value === "achievements") void loadAchievements();
          }}
        >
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
      <div class="toolbar sticky-filters" use:sticky={"achievements"}>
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
        {#if lockedSecrets.length}
          <button class="btn ghost" aria-pressed={allSecretsRevealed} onclick={toggleAllSecrets}>
            <Icon name="lock" size={16} />
            {allSecretsRevealed ? "Hide secrets" : "Show secrets"}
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
            {@const secretRow = a.isSecret && !a.unlocked}
            {@const hidden = hiddenSecret(a)}
            <li class:unlocked={a.unlocked} class:tappable={secretRow}>
              {#if secretRow}
                <button
                  class="ach-btn"
                  aria-expanded={!hidden}
                  title={hidden ? "Reveal secret achievement" : "Hide secret achievement"}
                  onclick={() => toggleSecret(a.id)}
                >
                  <div class="icon locked">
                    {#if hidden}
                      <div class="secret"><Icon name="lock" size={20} /></div>
                    {:else}
                      <Cover src={a.icon} placeholder="trophy" />
                    {/if}
                  </div>
                  <div class="text" class:expanded={!hidden}>
                    <strong>{hidden ? "Secret achievement" : a.name}</strong>
                    <p title={describe(a)}>{describe(a)}</p>
                    <span class="sub">
                      {#if progress}
                        {progress}
                      {:else}
                        {hidden ? "Secret · tap to reveal" : "Secret · tap to hide"}
                      {/if}
                      {#if rarity}<span class:rare={(a.rarity?.percentage ?? 100) < 10}>
                          · {rarity}
                        </span>{/if}
                    </span>
                  </div>
                  <span class="score">{a.gamerscore} G</span>
                </button>
              {:else}
                <div class="icon" class:locked={!a.unlocked}>
                  <Cover src={a.icon} placeholder="trophy" />
                </div>
                <div class="text">
                  <strong>{a.name}</strong>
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
              {/if}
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
          <CaptureGrid
            scope={{ kind: null, game: game.name, titleId: game.titleId }}
            items={[]}
            bind:selecting
            min={220}
          />
        </div>
      {:else}
        <div class="bleed">
          <CaptureGrid
            scope={{ kind: null, game: game.name, titleId: game.titleId }}
            items={gameCaptures}
            bind:selecting
            min={220}
          />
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
  .detail-nav {
    display: flex;
    gap: 8px;
    margin-left: -12px;
    margin-bottom: 12px;
  }
  .identity {
    display: flex;
    gap: 24px;
    align-items: flex-start;
  }
  .banner + .head .poster {
    margin-top: -96px;
  }
  .banner + .head .detail-nav {
    position: absolute;
    top: 12px;
    left: calc(var(--gutter) - 12px);
    margin: 0;
    z-index: 1;
  }
  .banner + .head .detail-nav .ghost:not(:hover) {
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
    display: grid;
    grid-template-columns: minmax(180px, 1fr) fit-content(55%);
    column-gap: 16px;
    row-gap: 0;
    align-items: start;
  }
  h1 {
    margin: 0 0 8px;
    grid-column: 1;
    grid-row: 1;
    min-width: 0;
    font-size: 30px;
    font-weight: 600;
    line-height: 1.15;
    overflow: hidden;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-bottom: 14px;
    grid-column: 1;
    grid-row: 2;
  }
  .quick {
    display: flex;
    flex-wrap: wrap;
    gap: 8px 32px;
    margin: 0;
    grid-column: 1 / -1;
    grid-row: 3;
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
  .was {
    margin-left: 6px;
    color: var(--faint);
    font-weight: 600;
    text-decoration: line-through;
  }
  .install {
    grid-column: 2;
    grid-row: 1 / span 2;
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    align-items: center;
    gap: 8px;
  }
  .install-group {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .install-status {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 36px;
    padding: 0 14px;
    border-radius: var(--radius);
    background: var(--raised);
    color: var(--text);
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
  }
  .install-status:has(small) {
    height: auto;
    padding-block: 6px;
  }
  .install-status small {
    display: block;
    font-weight: 400;
    color: var(--muted);
  }
  .install-bar {
    position: absolute;
    left: 0;
    bottom: 0;
    height: 3px;
    background: var(--green);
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
  .toolbar.sticky-filters {
    padding-block: 8px;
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
    cursor: text;
  }
  .find:focus-within {
    outline: 2px solid var(--green);
    outline-offset: -2px;
  }
  .find input {
    width: 140px;
    border: 0;
    background: transparent;
    color: var(--text);
    font: inherit;
  }
  .find input:focus-visible {
    outline: none;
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
  .achievements li.tappable {
    padding: 0;
  }
  .ach-btn {
    width: 100%;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px 12px 8px 8px;
    border: 0;
    border-radius: inherit;
    background: transparent;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .ach-btn:hover {
    background: var(--raised);
  }
  .ach-btn:focus-visible {
    outline: 2px solid var(--green);
    outline-offset: -2px;
  }
  .text.expanded p {
    white-space: normal;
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
  @media (max-width: 960px) {
    .title {
      grid-template-columns: 1fr;
    }
    .chips {
      grid-row: 2;
    }
    .install {
      grid-column: 1;
      grid-row: 3;
      flex-wrap: wrap;
      justify-content: flex-start;
      margin-bottom: 14px;
    }
    .quick {
      grid-row: 4;
    }
  }
</style>
