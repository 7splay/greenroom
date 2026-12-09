<script lang="ts">
  import { onMount } from "svelte";
  import Icon from "../components/Icon.svelte";
  import PageHeader from "../components/PageHeader.svelte";
  import { api, type Console } from "../lib/api";
  import { formatBytes, powerLabel } from "../lib/format";
  import { app } from "../lib/state.svelte";

  let consoles = $state<Console[]>([]);
  let loading = $state(false);
  let loaded = $state(false);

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

  const used = (s: Console["storage"][number]) =>
    s.totalBytes && s.freeBytes != null ? Math.min(1, Math.max(0, 1 - s.freeBytes / s.totalBytes)) : null;

  onMount(() => {
    void refresh();
    const onRefresh = () => void refresh();
    window.addEventListener("app:refresh", onRefresh);
    return () => window.removeEventListener("app:refresh", onRefresh);
  });
</script>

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
      <article class="console" tabindex="-1">
        <div class="art" class:on={state === "On"}><Icon name="consoles" size={44} stroke={1.6} /></div>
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
          {#each item.storage as storage (storage.name)}
            {@const fraction = used(storage)}
            <div class="storage">
              <div class="row">
                <span>{storage.name}{storage.isDefault ? " · default" : ""}</span>
                {#if formatBytes(storage.freeBytes) && formatBytes(storage.totalBytes)}
                  <span class="muted">
                    {formatBytes(storage.freeBytes)} free of {formatBytes(storage.totalBytes)}
                  </span>
                {/if}
              </div>
              {#if fraction != null}
                <div class="progress"><span style:width={`${Math.round(fraction * 100)}%`}></span></div>
              {/if}
            </div>
          {/each}
        </div>
      </article>
    {/each}
  </div>
  <p class="note">
    <Icon name="info" size={16} />
    <span>
      Read-only for now. For Remote Play, try
      <a href="https://github.com/unknownskl/greenlight" target="_blank" rel="noreferrer">Greenlight</a>.
    </span>
  </p>
{/if}

<style>
  .list {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(420px, 1fr));
    gap: 16px;
    padding: 6px 32px 16px;
  }
  .console {
    display: flex;
    gap: 18px;
    padding: 18px;
    border-radius: var(--radius);
    background: var(--surface);
    border: 1px solid var(--line);
  }
  .art {
    flex: none;
    width: 84px;
    height: 84px;
    border-radius: 16px;
    display: grid;
    place-items: center;
    background: var(--raised);
    color: var(--muted);
  }
  .art.on {
    color: var(--green-bright);
    background: radial-gradient(circle, rgba(63, 196, 63, 0.25), var(--raised) 70%);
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
    font-size: 19px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .model,
  .muted {
    margin: 0;
    color: var(--muted);
  }
  .power {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
    font-weight: 700;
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
  .power.on .dot {
    box-shadow: 0 0 10px var(--green-bright);
  }
  .power.standby {
    color: var(--gold);
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .storage {
    display: flex;
    flex-direction: column;
    gap: 5px;
    font-size: 13px;
  }
  .row {
    display: flex;
    justify-content: space-between;
    gap: 8px;
  }
  .note {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 4px 32px 32px;
    color: var(--muted);
  }
  .note a {
    color: var(--green-bright);
  }
</style>
