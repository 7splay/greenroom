<script lang="ts">
  import { autoRefresh } from "../lib/auto-refresh";
  import { onMount, tick } from "svelte";
  import Icon from "../components/Icon.svelte";
  import PageHeader from "../components/PageHeader.svelte";
  import { api, type Console } from "../lib/api";
  import ConsoleStorage from "../components/ConsoleStorage.svelte";
  import { powerLabel } from "../lib/format";
  import { app } from "../lib/state.svelte";
  import Remote from "./Remote.svelte";

  let consoles = $state<Console[]>([]);
  let loading = $state(false);
  let loaded = $state(false);
  let remoteId = $state<string | null>(null);
  let section = $state<"remote" | "apps">("remote");

  function openConsole(id: string, tab: typeof section) {
    section = tab;
    remoteId = id;
  }

  const remote = $derived(consoles.find((c) => c.id === remoteId) ?? null);

  async function closeRemote() {
    const id = remoteId;
    remoteId = null;
    void refresh();
    await tick();
    document
      .querySelector<HTMLElement>(`[data-console-id="${CSS.escape(id ?? "")}"] .open-${section}`)
      ?.focus();
  }

  let waking = $state<string | null>(null);

  async function wake(item: Console) {
    if (waking) return;
    waking = item.id;
    try {
      await api.remote(item.id, "power.wakeUp");
      app.notify(`Turning on ${item.name}.`);
    } catch (error) {
      app.fail(error);
    } finally {
      waking = null;
    }
  }

  async function refresh() {
    if (loading) return;
    loading = true;
    try {
      consoles = await api.listConsoles();
      loaded = true;
    } catch (error) {
      app.fail(error);
    } finally {
      loading = false;
    }
  }

  onMount(() => {
    void refresh();
    // Also while the remote is open: it shows the refreshed power state.
    const onRefresh = () => void refresh();
    window.addEventListener("app:refresh", onRefresh);
    const stop = autoRefresh(30_000, onRefresh);
    return () => {
      stop();
      window.removeEventListener("app:refresh", onRefresh);
    };
  });
</script>

{#if remote}
  {#key remote.id}<Remote
      device={remote}
      initialTab={section}
      onclose={closeRemote}
      onpower={refresh}
    />{/key}
{/if}

<div hidden={!!remote}>
  <PageHeader title="Consoles" subtitle={loaded ? `${consoles.length} linked` : undefined}>
    <button class="btn icon-only" title="Refresh (Ctrl+R)" onclick={refresh} disabled={loading}>
      <Icon name="refresh" />
    </button>
  </PageHeader>

  {#if loading && !loaded}
    <div class="empty">
      <div class="spinner"></div>
      <p>Looking for your consoles…</p>
    </div>
  {:else if !consoles.length}
    <div class="empty">
      <Icon name="consoles" size={40} />
      <h2>No consoles</h2>
      <p>Turn on “Allow remote features” on your Xbox to see it here.</p>
    </div>
  {:else}
    <div class="list">
      {#each consoles as item (item.id)}
        {@const state = powerLabel(item.powerState)}
        <article class="console" data-console-id={item.id}>
          <div class="art" class:on={state === "On"}><Icon name="consoles" size={40} stroke={1.6} /></div>
          <div class="body">
            <div class="head">
              <h2>{item.name}</h2>
              <span class="power" class:on={state === "On"} class:standby={state === "Standby"}>
                <span class="dot"></span>{state}
              </span>
            </div>
            <p class="model">{item.model}</p>
            <div class="chips">
              <span class="chip" class:green={item.remoteManagementEnabled}>
                Remote features {item.remoteManagementEnabled ? "on" : "off"}
              </span>
              <span class="chip" class:green={item.streamingEnabled}>
                Streaming {item.streamingEnabled ? "on" : "off"}
              </span>
            </div>
            <ConsoleStorage
              device={item}
              visible={!remote}
              open={() => openConsole(item.id, "apps")}
              {refresh}
            />
            <div class="actions">
              <button class="btn primary open-remote" onclick={() => openConsole(item.id, "remote")}>
                <Icon name="gamepad" size={17} /> Remote
              </button>
              {#if item.remoteManagementEnabled}
                <button class="btn open-apps" onclick={() => openConsole(item.id, "apps")}>
                  <Icon name="games" size={17} /> Manage games
                </button>
              {/if}
              {#if state !== "On" && item.remoteManagementEnabled}
                <button class="btn" disabled={!!waking} onclick={() => wake(item)}>
                  <Icon name="power" size={17} />
                  {waking === item.id ? "Turning on…" : "Turn on"}
                </button>
              {/if}
            </div>
          </div>
        </article>
      {/each}
    </div>
    <p class="note">
      <Icon name="info" size={16} />
      <span>To use remote control, turn on “Remote features” on your Xbox.</span>
    </p>
  {/if}
</div>

<style>
  .list {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(420px, 1fr));
    gap: 16px;
    padding: 6px var(--gutter) 16px;
  }
  .console {
    display: flex;
    gap: 18px;
    padding: 18px;
    border-radius: var(--radius);
    background: var(--surface);
  }
  .art {
    flex: none;
    width: 72px;
    height: 72px;
    border-radius: var(--radius);
    display: grid;
    place-items: center;
    background: var(--raised);
    color: var(--muted);
  }
  .art.on {
    color: var(--green-bright);
  }
  .body {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  h2 {
    flex: 1;
    margin: 0;
    font-size: 18px;
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .model {
    margin: 0;
    color: var(--muted);
  }
  .power {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
    font-weight: 600;
    color: var(--muted);
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: currentColor;
  }
  .power.on {
    color: var(--green-bright);
  }
  .power.standby {
    color: var(--gold);
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 6px;
  }
  .note {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 4px var(--gutter) 32px;
    color: var(--muted);
  }
</style>
