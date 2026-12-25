<script lang="ts">
  import { autoRefresh } from "../lib/auto-refresh";
  import { onMount, tick, untrack } from "svelte";
  import { SvelteMap } from "svelte/reactivity";
  import Cover from "../components/Cover.svelte";
  import Icon from "../components/Icon.svelte";
  import {
    api,
    errorText,
    isCommandError,
    type Console,
    type InstalledApp,
    type InstallEvent,
    type RemoteAction,
  } from "../lib/api";
  import { downloadId, remainingTime, sampleDownload, type DownloadSample } from "../lib/downloads";
  import { formatBytes, powerLabel, relativeTime } from "../lib/format";
  import { games } from "../lib/games.svelte";
  import { formatKeyCode, formatShortKeyCode, type ControlAction } from "../lib/keymap";
  import { keymap } from "../lib/keymap.svelte";
  import {
    activeInstalls,
    cancelInstallPrompt,
    consoleInstallState,
    installedArt,
    recentInstalledApps,
    findPendingInstall,
    forgetPendingInstall,
    installStatusText,
    manageBlocked,
    mapInput,
    pollOperation,
    POWER_ACTIONS,
    remoteHints,
    streamBlocked,
    uninstallPrompt,
    type PowerAction,
  } from "../lib/remote";
  import { app } from "../lib/state.svelte";

  type Tab = "remote" | "apps";
  let {
    device,
    initialTab = "remote",
    onclose,
    onpower,
  }: {
    device: Console;
    initialTab?: Tab;
    onclose: () => void;
    onpower?: () => void;
  } = $props();
  let tab = $state<Tab>(untrack(() => initialTab));
  let passthrough = $state(false);
  let flash = $state<RemoteAction | null>(null);
  let busy = $state<string | null>(null);
  let lastError = $state("");
  let apps = $state<InstalledApp[]>([]);
  let installs = $state<InstallEvent[]>([]);
  const samples = new SvelteMap<string, DownloadSample>();
  let queueGeneration = 0;
  let queueLoading = $state(false);
  let queueLoaded = $state(false);
  let queueError = $state(false);
  let appsLimit = $state(30);
  let queueLimit = $state(20);
  const pending = games.pendingInstalls;
  const submissions = $derived([...pending].filter(([key]) => key.startsWith(`${device.id}:`)));
  const queue = $derived.by(() => {
    const rows = [...installs];
    for (const [key, submission] of submissions) {
      if (!installs.some((event) => findPendingInstall(pending, device.id, event)?.[0] === key)) {
        rows.push(submission.event);
      }
    }
    // Xbox returns events by recency. Keep active transfers ahead of waiting items.
    const waiting = (event: InstallEvent) =>
      /^(queued|pending|install sent|sending install)$/i.test(event.transferState ?? "");
    return rows.sort((a, b) => Number(waiting(a)) - Number(waiting(b)));
  });
  let appsLoading = $state(false);
  let appsLoaded = $state(false);
  let appsError = $state("");
  /** Row being uninstalled (spinner shown in place of its trash button). */
  let removing = $state<string | null>(null);
  /**
   * Uninstalled ids kept hidden for a while: Xbox's installed list lags behind the console,
   * so a refresh right after a successful uninstall still contains the game.
   */
  const removed = new SvelteMap<string, number>();
  const REMOVED_TTL = 10 * 60_000;
  let recheckTimer: ReturnType<typeof setTimeout> | undefined;
  let backButton = $state<HTMLButtonElement>();
  let closed = false;

  const power = $derived(powerLabel(device.powerState));
  const awake = $derived(power === "On");
  const enabled = $derived(device.remoteManagementEnabled);
  const ready = $derived(enabled && awake);
  const blocked = $derived(manageBlocked(device));
  const streamBlock = $derived(streamBlocked(device));
  const hints = $derived(remoteHints(keymap.bindings));
  const key = (action: ControlAction) => formatShortKeyCode(keymap.bindings[action]);
  const toggleKey = $derived(formatKeyCode(keymap.bindings.toggle));
  const badgeKey = $derived(keymap.bindings.badge ? formatKeyCode(keymap.bindings.badge) : null);

  let lastSent = 0;
  let flashTimer: ReturnType<typeof setTimeout> | undefined;

  /** Sends one button or media command. Fire-and-forget: Xbox only queues it. */
  async function send(action: RemoteAction) {
    flash = action;
    clearTimeout(flashTimer);
    flashTimer = setTimeout(() => (flash = null), 160);
    const now = Date.now();
    if (now - lastSent < 90) return;
    lastSent = now;
    try {
      await api.remote(device.id, action);
      lastError = "";
    } catch (error) {
      lastError = errorText(error);
      if (typeof error === "object" && error && "kind" in error && error.kind !== "message") app.fail(error);
    }
  }

  async function powerCommand(action: PowerAction) {
    if (busy) return;
    if (action !== "power.wakeUp") {
      const ok = await app.confirm({
        title: `${POWER_ACTIONS[action].label} ${device.name}?`,
        body:
          action === "power.turnOff"
            ? "Any game that's running will close. Unsaved progress may be lost."
            : "The console will restart. Any game that's running will close.",
        action: POWER_ACTIONS[action].label,
      });
      if (!ok) return;
    }
    busy = action;
    try {
      const sent = await api.remote(device.id, action);
      const result = sent.opId ? await waitFor(sent.opId) : null;
      if (result === "failed") return;
      app.notify(result === "succeeded" ? POWER_ACTIONS[action].done : "Command sent to your Xbox.");
      if (!closed) onpower?.();
    } catch (error) {
      app.fail(error);
    } finally {
      busy = null;
    }
  }

  /**
   * Polls the operation (~15 s by default); Xbox reports results asynchronously.
   * The command is already queued, so a status lookup that fails counts as pending.
   */
  async function waitFor(opId: string, tries = 10): Promise<"succeeded" | "failed" | "pending"> {
    let status;
    try {
      status = await pollOperation(() => api.remoteStatus(device.id, opId), { tries, stopped: () => closed });
    } catch (error) {
      if (isCommandError(error) && error.kind !== "message") throw error;
      void api.log(`remote status unavailable: ${errorText(error)}`);
      return "pending";
    }
    if (status.state === "failed") app.fail(status.message ?? "Your Xbox couldn't complete that.");
    return status.state;
  }

  // Both sections may need the same inventory when a submission is pending.
  let inventoryRequest: Promise<InstalledApp[]> | undefined;
  function inventoryForConsole() {
    return (inventoryRequest ??= api.installedApps(device.id).finally(() => {
      inventoryRequest = undefined;
    }));
  }

  function refreshGames() {
    void games.refresh(true, "history");
    void loadApps();
    void loadInstallEvents();
  }

  async function loadInstallEvents() {
    if (closed || !enabled || queueLoading) return;
    queueLoading = true;
    const generation = queueGeneration;
    const sent = submissions;
    const id = device.id;
    try {
      const [events, inventory] = await Promise.all([
        api.installEvents(id),
        sent.length ? inventoryForConsole().catch(() => null) : null,
      ]);
      if (closed || generation !== queueGeneration) return;
      const now = Date.now();
      const next = activeInstalls(events).filter((event) => {
        const at = event.instanceId ? removed.get(event.instanceId) : undefined;
        return at == null || now - at >= REMOVED_TTL;
      });
      const finished = installs.some((old) => !next.some((event) => downloadId(event) === downloadId(old)));
      for (const entry of sent) {
        const { productId, titleId } = entry[1].event;
        if (!productId) continue;
        const state = consoleInstallState(productId, titleId ?? "", inventory, events, entry[1], now);
        if (state?.kind === "installed" || state?.kind === "available") forgetPendingInstall(pending, entry);
      }
      for (const key of samples.keys()) {
        if (!next.some((event) => downloadId(event) === key)) samples.delete(key);
      }
      for (const event of next) {
        const key = downloadId(event);
        const sample = sampleDownload(event, samples.get(key), now);
        if (sample) samples.set(key, sample);
        else samples.delete(key);
      }
      installs = next;
      queueLoaded = true;
      queueError = false;
      if (finished || sent.length !== submissions.length) {
        if (tab === "apps") void loadApps();
        else appsLoaded = false;
        if (games.installedLoaded) void games.refreshInstalled();
      }
    } catch (error) {
      if (closed) return;
      queueError = true;
      samples.clear();
      if (isCommandError(error) && error.kind !== "message") app.fail(error);
      else void api.log(`install events unavailable: ${errorText(error)}`);
    } finally {
      queueLoading = false;
    }
  }

  async function loadApps() {
    if (appsLoading) return;
    // Load title history so installed rows get cover art and real lastPlayed timestamps.
    games.ensurePlayed();
    appsLoading = true;
    appsError = "";
    try {
      const list = await inventoryForConsole();
      const now = Date.now();
      for (const [id, at] of removed) {
        if (now - at > REMOVED_TTL || !list.some((a) => a.instanceId === id)) removed.delete(id);
      }
      apps = list.filter((a) => !a.instanceId || !removed.has(a.instanceId));
      appsLoaded = true;
    } catch (error) {
      appsError = errorText(error);
      app.fail(error);
    } finally {
      appsLoading = false;
    }
  }

  async function launch(item: InstalledApp) {
    if (!item.productId || busy) return;
    busy = `launch:${item.productId}`;
    try {
      await api.launchApp(device.id, item.productId);
      app.notify(`Opening ${item.name} on ${device.name}.`);
    } catch (error) {
      app.fail(error);
    } finally {
      busy = null;
    }
  }

  /** Asks first, shows a spinner on the row while the console works, then hides it. */
  async function uninstall(item: InstalledApp) {
    const instanceId = item.instanceId;
    if (!instanceId || busy || blocked) return;
    if (!(await app.confirm(uninstallPrompt(item, device.name)))) return;
    const pending = games.pendingInstalls;
    const entry = findPendingInstall(pending, device.id, item);
    busy = `uninstall:${instanceId}`;
    removing = instanceId;
    try {
      const sent = await api.uninstallApp(device.id, instanceId);
      const result = sent.opId ? await waitFor(sent.opId, 20) : "pending";
      if (result === "failed") return;
      if (result === "succeeded") forgetPendingInstall(pending, entry);
      removed.set(instanceId, Date.now());
      apps = apps.filter((a) => a.instanceId !== instanceId);
      app.notify(
        result === "succeeded"
          ? `Uninstalled ${item.name} from ${device.name}.`
          : `Uninstall sent to ${device.name}. It can take a minute to finish.`,
      );
      // Recheck once the list has had time to catch up; the id stays hidden until it does.
      clearTimeout(recheckTimer);
      recheckTimer = setTimeout(() => {
        if (!closed && tab === "apps") void loadApps();
      }, 30_000);
    } catch (error) {
      app.fail(error);
    } finally {
      busy = null;
      removing = null;
    }
  }

  async function cancelDownload(ev: InstallEvent) {
    const instanceId = ev.instanceId;
    if (!instanceId || busy || blocked) return;
    if (!(await app.confirm(cancelInstallPrompt(ev.name, device.name)))) return;
    const pending = games.pendingInstalls;
    const entry = findPendingInstall(pending, device.id, ev);
    busy = `cancel:${instanceId}`;
    removing = instanceId;
    try {
      const sent = await api.uninstallApp(device.id, instanceId);
      const result = sent.opId ? await waitFor(sent.opId, 20) : "pending";
      if (result === "failed") return;
      if (result === "succeeded") forgetPendingInstall(pending, entry);
      if (closed) return;
      if (result === "succeeded") {
        queueGeneration++;
        removed.set(instanceId, Date.now());
        installs = installs.filter((item) => item.instanceId !== instanceId);
      }
      app.notify(
        result === "succeeded"
          ? `Canceled ${ev.name} download on ${device.name}.`
          : `Cancel sent to ${device.name}.`,
      );
      void loadInstallEvents();
    } catch (error) {
      app.fail(error);
    } finally {
      busy = null;
      removing = null;
    }
  }

  $effect(() => {
    if (tab !== "apps" || !enabled) return;
    untrack(() => {
      refreshGames();
    });
  });

  $effect(() => {
    if (tab !== "apps" || !enabled) return;
    const delay = installs.length && !queueError ? 5_000 : 20_000;
    const timer = setInterval(() => {
      if (!closed) void loadInstallEvents();
    }, delay);
    return () => clearInterval(timer);
  });

  $effect(() => {
    if (!passthrough) return;
    app.inputCapture = (input) => {
      const mapped = mapInput(input, keymap.bindings);
      if (!mapped) return false;
      if ("ignore" in mapped) return true;
      if ("exit" in mapped) passthrough = false;
      else void send(mapped.action);
      return true;
    };
    const unregister = app.registerBack(() => {
      passthrough = false;
      return true;
    });
    return () => {
      app.inputCapture = null;
      unregister();
    };
  });

  $effect(() => {
    if (!ready || tab !== "remote") passthrough = false;
  });

  onMount(() => {
    void api.log("remote opened");
    void tick().then(() => backButton?.focus({ preventScroll: true }));
    const unregister = app.registerBack(() => {
      onclose();
      return true;
    });
    const refresh = () => {
      if (tab === "apps" && enabled) refreshGames();
    };
    const stop = autoRefresh(60_000, () => {
      if (tab === "apps" && enabled && !busy) {
        void games.refresh(true, "history");
        void loadApps();
      }
    });
    window.addEventListener("app:refresh", refresh);
    return () => {
      stop();
      closed = true;
      unregister();
      window.removeEventListener("app:refresh", refresh);
      clearTimeout(flashTimer);
      clearTimeout(recheckTimer);
    };
  });

  const recentApps = $derived(recentInstalledApps(apps, games.items));

  const FACE: Array<{ key: "Y" | "X" | "B" | "A"; action: ControlAction; area: string }> = [
    { key: "Y", action: "y", area: "y" },
    { key: "X", action: "x", area: "x" },
    { key: "B", action: "b", area: "b" },
    { key: "A", action: "a", area: "a" },
  ];
  // The chevron icon points down; each button turns it.
  const DPAD: Array<{
    key: "Up" | "Down" | "Left" | "Right";
    action: ControlAction;
    area: string;
    turn: number;
  }> = [
    { key: "Up", action: "dpadUp", area: "up", turn: 180 },
    { key: "Left", action: "dpadLeft", area: "left", turn: 90 },
    { key: "Right", action: "dpadRight", area: "right", turn: -90 },
    { key: "Down", action: "dpadDown", area: "down", turn: 0 },
  ];
</script>

<article class="remote">
  <header class="head">
    <button class="btn ghost back" bind:this={backButton} onclick={onclose} title="Back (Esc)">
      <Icon name="back" size={18} /> Consoles
    </button>
    <div class="title-row">
      <div>
        <h1>{device.name}</h1>
        <p class="sub">
          <span class="state" class:on={awake} class:standby={power === "Standby"}>{power}</span>
          · {device.model}
        </p>
      </div>
      <div class="power">
        <button
          class="btn"
          class:primary={!awake}
          disabled={!enabled || awake || !!busy}
          onclick={() => powerCommand("power.wakeUp")}
        >
          <Icon name="power" size={17} />
          {busy === "power.wakeUp" ? "Turning on…" : "Turn on"}
        </button>
        <button class="btn" disabled={!ready || !!busy} onclick={() => powerCommand("power.turnOff")}>
          <Icon name="power" size={17} />
          {busy === "power.turnOff" ? "Turning off…" : "Turn off"}
        </button>
        <button class="btn" disabled={!ready || !!busy} onclick={() => powerCommand("power.reboot")}>
          <Icon name="restart" size={17} />
          {busy === "power.reboot" ? "Restarting…" : "Restart"}
        </button>
      </div>
    </div>
  </header>

  {#if !enabled}
    <div class="notice error" role="alert">
      <Icon name="alert" size={18} />
      <div>
        <strong>Remote features are off on this console.</strong>
        <p>
          On the Xbox, go to Settings › Devices &amp; connections › Remote features and turn on “Enable remote
          features”.
        </p>
      </div>
    </div>
  {:else if !awake}
    <div class="notice" role="status">
      <Icon name="info" size={18} />
      <div>
        <strong>{device.name} is {power === "Standby" ? "in standby" : "off"}.</strong>
        <p>
          {#if tab === "remote"}
            Turn it on to use the remote. Waking from off needs the “Sleep” power mode (Settings › General ›
            Power options).
          {:else if power === "Standby"}
            Downloads can continue in standby. It may take a while for the list to update.
          {:else}
            Turn it on to manage games and downloads.
          {/if}
        </p>
      </div>
    </div>
  {/if}

  <div class="tabs" role="tablist" aria-label="Remote sections">
    <button role="tab" aria-selected={tab === "remote"} onclick={() => (tab = "remote")}>Remote</button>
    <button role="tab" aria-selected={tab === "apps"} onclick={() => (tab = "apps")}> Manage games </button>
  </div>

  <div class="panel" role="tabpanel">
    {#if tab === "remote"}
      <div class="bar">
        <button
          class="btn primary"
          title={streamBlock ?? "Open Remote Play in a new window"}
          disabled={!!streamBlock}
          onclick={() => api.openStreamWindow(device.id, device.name).catch((e) => app.fail(e))}
        >
          <Icon name="play" size={16} /> Start Remote Play
        </button>
        <button
          class="btn"
          class:primary={passthrough}
          aria-pressed={passthrough}
          disabled={!ready}
          onclick={() => (passthrough = !passthrough)}
        >
          <Icon name="gamepad" size={18} />
          {passthrough ? "Controlling console · Esc or LB to stop" : "Use keyboard & controller"}
        </button>
        <button
          class="btn"
          onclick={() => {
            passthrough = false;
            app.openControls();
          }}
        >
          <Icon name="settings" size={16} /> Controls
        </button>
        {#if lastError}<span class="error-text" role="alert">{lastError}</span>{/if}
      </div>
      <p class="stream-hint">
        In Remote Play, press <kbd>{toggleKey}</kbd> to toggle the keyboard controller{#if badgeKey}
          and <kbd>{badgeKey}</kbd> to hide its badge{/if}. Every button below shows its current key.
      </p>

      <div class="pad" class:live={passthrough} class:disabled={!ready} aria-disabled={!ready}>
        <div class="shoulders" aria-disabled="true" title="Bumpers and triggers are streaming only">
          <div class="shoulder-pair">
            <div class="shoulder-cap trigger">
              <span class="btn-id">LT</span>
              <kbd class="key-badge">{key("lt") || "—"}</kbd>
            </div>
            <div class="shoulder-cap bumper">
              <span class="btn-id">LB</span>
              <kbd class="key-badge">{key("lb") || "—"}</kbd>
            </div>
          </div>
          <span class="stream-only-label">Bumpers &amp; triggers · Streaming only</span>
          <div class="shoulder-pair">
            <div class="shoulder-cap bumper">
              <span class="btn-id">RB</span>
              <kbd class="key-badge">{key("rb") || "—"}</kbd>
            </div>
            <div class="shoulder-cap trigger">
              <span class="btn-id">RT</span>
              <kbd class="key-badge">{key("rt") || "—"}</kbd>
            </div>
          </div>
        </div>

        <div class="pad-main">
          <div class="left-col">
            <div
              class="stick-block"
              aria-disabled="true"
              title="Left stick (streaming only; its keys drive D-pad here)"
            >
              <div class="stick-well">
                <span class="stick-dir up">{key("lsUp") || "—"}</span>
                <span class="stick-dir left">{key("lsLeft") || "—"}</span>
                <div class="stick-cap">
                  <span>LS</span>
                  {#if key("lsClick")}<span class="stick-click">{key("lsClick")}</span>{/if}
                </div>
                <span class="stick-dir right">{key("lsRight") || "—"}</span>
                <span class="stick-dir down">{key("lsDown") || "—"}</span>
              </div>
              <span class="stream-only-label">Streaming · drives D-pad here</span>
            </div>

            <div class="dpad" role="group" aria-label="D-pad">
              {#each DPAD as { key: dirKey, action, area, turn } (dirKey)}
                <button
                  class="dir {area}"
                  class:hit={flash === `key.${dirKey}`}
                  disabled={!ready}
                  aria-label={dirKey}
                  title={`${dirKey}${key(action) ? ` (${key(action)})` : ""}`}
                  onclick={() => send(`key.${dirKey}`)}
                >
                  <span class="turn" style:transform={`rotate(${turn}deg)`}>
                    <Icon name="chevron" size={18} stroke={2.4} />
                  </span>
                  {#if key(action)}<span class="cap-key">{key(action)}</span>{/if}
                </button>
              {/each}
            </div>
          </div>

          <div class="center">
            <button
              class="round"
              class:hit={flash === "key.Nexus"}
              disabled={!ready}
              title={`Xbox button${key("nexus") ? ` (${key("nexus")})` : ""}`}
              onclick={() => send("key.Nexus")}
            >
              <Icon name="gamepad" size={24} />
              {#if key("nexus")}<span class="cap-key">{key("nexus")}</span>{/if}
            </button>
            <div class="pair">
              <button
                class="small"
                class:hit={flash === "key.View"}
                disabled={!ready}
                title={`View${key("view") ? ` (${key("view")})` : ""}`}
                onclick={() => send("key.View")}
              >
                <Icon name="view" size={15} />
                {#if key("view")}<span class="cap-key">{key("view")}</span>{/if}
              </button>
              <button
                class="small"
                class:hit={flash === "key.Menu"}
                disabled={!ready}
                title={`Menu${key("menu") ? ` (${key("menu")})` : ""}`}
                onclick={() => send("key.Menu")}
              >
                <Icon name="menu" size={15} />
                {#if key("menu")}<span class="cap-key">{key("menu")}</span>{/if}
              </button>
            </div>
            <button class="btn ghost" disabled={!ready} onclick={() => send("shell.home")}>
              <Icon name="home" size={16} /> Home
            </button>
          </div>

          <div class="right-col">
            <div class="face" role="group" aria-label="Buttons">
              {#each FACE as { key: faceKey, action, area } (faceKey)}
                <button
                  class="face-btn {area}"
                  class:hit={flash === `key.${faceKey}`}
                  disabled={!ready}
                  title={`${faceKey}${key(action) ? ` (${key(action)})` : ""}`}
                  onclick={() => send(`key.${faceKey}`)}
                >
                  <span class="face-letter">{faceKey}</span>
                  {#if key(action)}<span class="cap-key">{key(action)}</span>{/if}
                </button>
              {/each}
            </div>

            <div class="stick-block" aria-disabled="true" title="Right stick is streaming only">
              <div class="stick-well">
                <span class="stick-dir up">{key("rsUp") || "—"}</span>
                <span class="stick-dir left">{key("rsLeft") || "—"}</span>
                <div class="stick-cap">
                  <span>RS</span>
                  {#if key("rsClick")}<span class="stick-click">{key("rsClick")}</span>{/if}
                </div>
                <span class="stick-dir right">{key("rsRight") || "—"}</span>
                <span class="stick-dir down">{key("rsDown") || "—"}</span>
              </div>
              <span class="stream-only-label">Streaming only</span>
            </div>
          </div>
        </div>
      </div>

      <div class="strips">
        <section>
          <h2>Media</h2>
          <div class="strip">
            <button
              class="btn icon-only"
              class:hit={flash === "media.previous"}
              disabled={!ready}
              title="Previous"
              onclick={() => send("media.previous")}
            >
              <Icon name="previous" size={18} />
            </button>
            <button
              class="btn icon-only"
              class:hit={flash === "media.play"}
              disabled={!ready}
              title="Play"
              onclick={() => send("media.play")}
            >
              <Icon name="play" size={18} />
            </button>
            <button
              class="btn icon-only"
              class:hit={flash === "media.pause"}
              disabled={!ready}
              title="Pause"
              onclick={() => send("media.pause")}
            >
              <Icon name="pause" size={18} />
            </button>
            <button
              class="btn icon-only"
              class:hit={flash === "media.next"}
              disabled={!ready}
              title="Next"
              onclick={() => send("media.next")}
            >
              <Icon name="next" size={18} />
            </button>
          </div>
        </section>
        <section>
          <h2>Volume</h2>
          <div class="strip">
            <button
              class="btn icon-only"
              class:hit={flash === "audio.volumeDown"}
              disabled={!ready}
              title="Volume down"
              onclick={() => send("audio.volumeDown")}
            >
              <Icon name="volumeDown" size={18} />
            </button>
            <button
              class="btn icon-only"
              class:hit={flash === "audio.volumeUp"}
              disabled={!ready}
              title="Volume up"
              onclick={() => send("audio.volumeUp")}
            >
              <Icon name="volumeUp" size={18} />
            </button>
            <button class="btn" disabled={!ready} onclick={() => send("audio.mute")}>
              <Icon name="mute" size={17} /> Mute
            </button>
            <button class="btn" disabled={!ready} onclick={() => send("audio.unmute")}>Unmute</button>
          </div>
          <p class="fine">Works when the console controls TV or receiver volume.</p>
        </section>
      </div>

      {#if passthrough}
        <dl class="hints" aria-label="Keyboard shortcuts">
          {#each hints as [key, does] (`${key}:${does}`)}
            <div>
              <dt><kbd>{key}</kbd></dt>
              <dd>{does}</dd>
            </div>
          {/each}
        </dl>
      {/if}
    {:else if !enabled}
      <p class="muted">Turn on remote features on the console to manage games and downloads.</p>
    {:else}
      <div class="bar">
        <h2 class="section-title">
          Download queue{#if queue.length}
            ({queue.length}){/if}
        </h2>
        <button
          class="btn icon-only"
          title="Refresh games and downloads"
          aria-label="Refresh games and downloads"
          disabled={appsLoading || queueLoading}
          onclick={refreshGames}
        >
          <Icon name="refresh" size={17} />
        </button>
        {#if queueError}
          <span class="error-text">Couldn't refresh downloads. Try again.</span>
        {:else if !queueLoaded}
          <span class="muted">Checking downloads…</span>
        {:else if !queue.length}
          <span class="muted">No downloads in the queue.</span>
        {/if}
      </div>
      {#if queue.length}
        <section class="queue" aria-label="Download queue">
          <ul class="apps">
            {#each queue.slice(0, queueLimit) as ev (downloadId(ev))}
              {@const eta = remainingTime(samples.get(downloadId(ev)))}
              <li class="queue-row">
                <div class="app-icon">
                  <Cover src={installedArt(ev, games.items)} placeholder="download" />
                </div>
                <div class="text">
                  <strong>{ev.name}</strong>
                  <span class="sub">
                    {installStatusText(ev)}{#if eta}
                      · {eta}{/if}
                  </span>
                  {#if ev.progress != null}
                    <div class="progress queue-progress" aria-hidden="true">
                      <span style:width={`${Math.round(ev.progress * 100)}%`}></span>
                    </div>
                  {/if}
                </div>
                {#if ev.instanceId}
                  <button
                    class="btn icon-only"
                    title={removing === ev.instanceId
                      ? "Cancelling…"
                      : (blocked ?? `Cancel ${ev.name} download`)}
                    aria-label={`Cancel ${ev.name} download`}
                    disabled={!!busy || !!blocked}
                    onclick={() => cancelDownload(ev)}
                  >
                    {#if removing === ev.instanceId}
                      <div class="spinner small-spin"></div>
                    {:else}
                      <Icon name="close" size={16} />
                    {/if}
                  </button>
                {/if}
              </li>
            {/each}
          </ul>
          {#if queueLimit < queue.length}
            <button class="btn more-games" onclick={() => (queueLimit += 20)}>Show more downloads</button>
          {/if}
        </section>
      {/if}
      <div class="bar">
        <h2 class="section-title">
          Installed games{#if appsLoaded}
            ({apps.length}){/if}
        </h2>
        {#if appsLoaded && appsError}
          <span class="error-text">Couldn't refresh installed games. Try again.</span>
        {:else if appsLoaded && apps.length}
          <span class="muted">{appsLoading ? "Refreshing…" : "Sorted by last used"}</span>
        {/if}
      </div>
      {#if appsLoading && !appsLoaded}
        <div class="bar">
          <div class="spinner"></div>
          <span class="muted">Loading installed games…</span>
        </div>
      {:else if appsError && !appsLoaded}
        <div class="bar">
          <span class="error-text">Couldn't load installed games.</span>
          <button class="btn" onclick={loadApps}>Try again</button>
        </div>
      {:else if !apps.length}
        <span class="muted">No installed games reported.</span>
      {:else}
        <ul class="apps">
          {#each recentApps.slice(0, appsLimit) as { item, played } (item.instanceId ?? item.productId ?? item.titleId ?? item.name)}
            <li>
              <div class="app-icon">
                <Cover src={installedArt(item, games.items)} placeholder="games" />
              </div>
              <div class="text">
                <strong>{item.name}</strong>
                <span class="sub">
                  {[formatBytes(item.sizeBytes), played ? relativeTime(played) : null]
                    .filter(Boolean)
                    .join(" · ")}
                </span>
              </div>
              <button
                class="btn"
                title={awake ? undefined : "Turn on the console to launch"}
                disabled={!awake || !item.productId || !!busy}
                onclick={() => launch(item)}
              >
                <Icon name="play" size={15} /> Launch
              </button>
              <button
                class="btn icon-only"
                title={removing === item.instanceId
                  ? "Uninstalling…"
                  : (blocked ??
                    (item.instanceId ? `Uninstall ${item.name}` : "This game can't be uninstalled remotely"))}
                aria-label={`Uninstall ${item.name}`}
                disabled={!!blocked || !item.instanceId || !!busy}
                aria-busy={removing === item.instanceId}
                onclick={() => uninstall(item)}
              >
                {#if removing === item.instanceId}<div class="spinner small-spin"></div>{:else}<Icon
                    name="trash"
                    size={16}
                  />{/if}
              </button>
            </li>
          {/each}
        </ul>
        {#if appsLimit < apps.length}
          <button class="btn more-games" onclick={() => (appsLimit += 30)}>Show more</button>
        {/if}
      {/if}
    {/if}
  </div>
</article>

<style>
  .remote {
    padding-bottom: 40px;
  }
  .head {
    padding: 16px var(--gutter) 0;
  }
  .back {
    margin-left: -12px;
    margin-bottom: 8px;
  }
  .title-row {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    justify-content: space-between;
    gap: 16px;
  }
  h1 {
    margin: 0;
    font-size: 28px;
    font-weight: 600;
  }
  .sub {
    margin: 4px 0 0;
    color: var(--muted);
    font-size: 13px;
  }
  .state {
    font-weight: 600;
  }
  .state.on {
    color: var(--green-bright);
  }
  .small-spin {
    width: 16px;
    height: 16px;
    border-width: 2px;
  }
  .state.standby {
    color: var(--gold);
  }
  .power {
    display: flex;
    gap: 8px;
  }
  .notice {
    display: flex;
    gap: 12px;
    margin: 20px var(--gutter) 0;
    padding: 12px 16px;
    border-radius: var(--radius);
    background: var(--raised);
    border-left: 4px solid var(--gold);
  }
  .notice.error {
    border-left-color: var(--danger);
  }
  .notice p {
    margin: 2px 0 0;
    color: var(--muted);
  }
  .tabs {
    margin: 20px var(--gutter) 0;
  }
  .panel {
    padding: 20px var(--gutter) 0;
  }
  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    margin-bottom: 10px;
  }
  .stream-hint {
    margin: 0 0 16px;
    font-size: 13px;
    color: var(--muted);
  }
  .error-text {
    color: var(--danger);
  }
  .pad {
    display: flex;
    flex-direction: column;
    gap: 20px;
    max-width: 820px;
    padding: 20px 28px 28px;
    border-radius: var(--radius);
    background: var(--surface);
    border: 1px solid var(--line);
    outline: 3px solid transparent;
  }
  .shoulders {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }
  .shoulder-pair {
    display: flex;
    gap: 8px;
  }
  .shoulder-cap {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 34px;
    padding: 0 10px;
    border-radius: var(--radius);
    background: var(--raised);
    border: 1px solid var(--line-strong);
    color: var(--muted);
    font-size: 12px;
    font-weight: 700;
  }
  .shoulder-cap.trigger {
    border-top-width: 2px;
  }
  .btn-id {
    color: var(--muted);
  }
  .key-badge {
    padding: 1px 5px;
    font-size: 11px;
    background: var(--surface);
    color: var(--text);
  }
  .stream-only-label {
    font-size: 11px;
    color: var(--faint);
    text-transform: uppercase;
    letter-spacing: 0.04em;
    text-align: center;
  }
  .pad-main {
    display: grid;
    grid-template-columns: 1fr auto 1fr;
    align-items: center;
    gap: 20px;
  }
  .left-col,
  .right-col {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 16px;
  }
  .stick-block {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
  }
  .stick-well {
    position: relative;
    width: 124px;
    height: 124px;
    border-radius: 50%;
    background: var(--raised);
    border: 2px solid var(--line-strong);
    display: grid;
    place-items: center;
  }
  .stick-dir {
    position: absolute;
    font-size: 12px;
    font-weight: 700;
    color: var(--text);
    line-height: 1;
  }
  .stick-dir.up {
    top: 8px;
    left: 50%;
    transform: translateX(-50%);
  }
  .stick-dir.down {
    bottom: 8px;
    left: 50%;
    transform: translateX(-50%);
  }
  .stick-dir.left {
    left: 9px;
    top: 50%;
    transform: translateY(-50%);
  }
  .stick-dir.right {
    right: 9px;
    top: 50%;
    transform: translateY(-50%);
  }
  .stick-cap {
    width: 54px;
    height: 54px;
    border-radius: 50%;
    background: var(--surface);
    border: 2px solid var(--line-strong);
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 1px;
    color: var(--muted);
    font-size: 12px;
    font-weight: 700;
  }
  .stick-click {
    font-size: 10px;
    color: var(--text);
  }
  .pad.live {
    outline-color: var(--green);
  }
  .pad.disabled {
    opacity: 0.6;
  }
  .dpad,
  .face {
    display: grid;
    grid-template-columns: repeat(3, 58px);
    grid-template-rows: repeat(3, 58px);
    gap: 6px;
  }
  .dpad {
    grid-template-areas:
      ". up ."
      "left . right"
      ". down .";
  }
  .face {
    grid-template-areas:
      ". y ."
      "x . b"
      ". a .";
  }
  .dir,
  .face-btn,
  .round,
  .small {
    border: 0;
    cursor: pointer;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 2px;
    background: var(--raised);
    color: var(--text);
    transition: background 0.08s;
  }
  .cap-key {
    font-size: 10px;
    font-weight: 600;
    line-height: 1;
    color: var(--muted);
    max-width: 50px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dir {
    border-radius: var(--radius);
  }
  .dir.up {
    grid-area: up;
  }
  .dir.down {
    grid-area: down;
  }
  .dir.left {
    grid-area: left;
  }
  .dir.right {
    grid-area: right;
  }
  .turn {
    display: grid;
  }
  .face-btn {
    border-radius: 50%;
    gap: 1px;
  }
  .face-letter {
    font-size: 18px;
    font-weight: 700;
    line-height: 1;
  }
  .face-btn.a {
    grid-area: a;
    color: #5dc21e;
  }
  .face-btn.b {
    grid-area: b;
    color: #f04a4a;
  }
  .face-btn.x {
    grid-area: x;
    color: #3c8de8;
  }
  .face-btn.y {
    grid-area: y;
    color: #f5bd1e;
  }
  .dir:hover:not(:disabled),
  .face-btn:hover:not(:disabled),
  .round:hover:not(:disabled),
  .small:hover:not(:disabled) {
    background: var(--hover);
  }
  .hit,
  .dir:active:not(:disabled),
  .face-btn:active:not(:disabled) {
    background: var(--green) !important;
    color: #fff !important;
  }
  .hit .cap-key {
    color: #fff;
  }
  .center {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 14px;
  }
  .round {
    width: 68px;
    height: 68px;
    border-radius: 50%;
  }
  .pair {
    display: flex;
    gap: 16px;
  }
  .small {
    width: 52px;
    height: 40px;
    border-radius: 16px;
  }
  .strips {
    display: flex;
    flex-wrap: wrap;
    gap: 40px;
    margin-top: 24px;
  }
  .strips h2 {
    margin: 0 0 8px;
    font-size: 13px;
    font-weight: 600;
    color: var(--muted);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  .strip {
    display: flex;
    gap: 6px;
  }
  .fine {
    margin: 6px 0 0;
    font-size: 12px;
    color: var(--faint);
  }
  .hints {
    display: flex;
    flex-wrap: wrap;
    gap: 8px 20px;
    margin: 24px 0 0;
    color: var(--muted);
    font-size: 13px;
  }
  .hints div {
    display: flex;
    gap: 6px;
    align-items: center;
  }
  .hints dd {
    margin: 0;
  }
  kbd {
    padding: 2px 6px;
    border-radius: 3px;
    background: var(--raised);
    font: inherit;
    font-weight: 600;
    color: var(--text);
  }
  .more-games {
    margin-top: 12px;
  }
  .apps {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
    max-width: 900px;
  }
  .queue {
    margin-bottom: 16px;
  }
  .section-title {
    margin: 0;
    font-size: 13px;
    font-weight: 600;
    color: var(--muted);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  .queue-row {
    padding: 10px 14px;
  }
  .queue-progress {
    margin-top: 8px;
    border-radius: 2px;
  }
  .apps li {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px 12px 8px 8px;
    border-radius: var(--radius);
    background: var(--surface);
  }
  .app-icon {
    position: relative;
    flex: none;
    width: 40px;
    height: 40px;
    border-radius: 2px;
    overflow: hidden;
    background: var(--raised);
    color: var(--muted);
  }
  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .text strong {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .muted {
    color: var(--muted);
  }
</style>
