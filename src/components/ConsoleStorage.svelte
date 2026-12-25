<script lang="ts">
  import { untrack } from "svelte";
  import { api, type Console, type InstallEvent } from "../lib/api";
  import { autoRefresh } from "../lib/auto-refresh";
  import { games } from "../lib/games.svelte";
  import { activeInstalls, installedArt, installStatusText } from "../lib/remote";
  import {
    currentTransfer,
    installDrive,
    projectedStorage,
    storageBaseline,
    sampleDownload,
    remainingTime,
    type StorageBaseline,
    type DownloadSample,
  } from "../lib/downloads";
  import { formatBytes } from "../lib/format";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";

  let {
    device,
    visible,
    open,
    refresh,
  }: { device: Console; visible: boolean; open: () => void; refresh: () => void } = $props();
  let queue = $state.raw<InstallEvent[]>([]);
  let sample = $state.raw<DownloadSample>();
  let baseline = $state.raw<StorageBaseline>();
  let failed = $state(false);
  const drive = $derived(installDrive(device.storage));
  const active = $derived(currentTransfer(queue));
  const featured = $derived(active ?? queue[0]);
  const eta = $derived(remainingTime(sample));
  const queued = $derived(
    queue.filter((e) => e !== featured && /^(queued|pending)$/i.test(e.transferState ?? "")).length,
  );
  const cover = $derived(featured ? installedArt(featured, games.items) : null);
  let artwork = $state<string | null>(null);

  $effect(() => {
    const id = featured?.productId;
    artwork = null;
    if (!visible || !id || cover) return;
    let stale = false;
    void api
      .gamePassProducts([id])
      .then((rows) => {
        const game = rows.find((g) => g.productId?.toLowerCase() === id.toLowerCase());
        if (!stale) artwork = game?.square ?? game?.cover ?? null;
      })
      .catch(() => {
        /* The download icon is the fallback for missing Store art. */
      });
    return () => {
      stale = true;
    };
  });

  const pollId = $derived(visible && device.remoteManagementEnabled ? device.id : null);
  // Manage games owns polling while it is open. Leave the baseline intact on return.
  $effect(() => {
    if (!pollId) return;
    const id = pollId;
    let stale = false;
    let busy = false;
    async function poll() {
      if (busy || stale) return;
      busy = true;
      try {
        const events = await api.installEvents(id);
        if (stale) return;
        const next = activeInstalls(events);
        const transfer = currentTransfer(next);
        if (queue.length && !next.length) refresh();
        baseline = storageBaseline(games.storageReports.get(id), drive, transfer);
        if (baseline) games.storageReports.set(id, baseline);
        else games.storageReports.delete(id);
        sample = transfer ? sampleDownload(transfer, sample, Date.now()) : undefined;
        queue = next;
        failed = false;
      } catch {
        if (!stale) {
          failed = true;
          queue = [];
          sample = undefined;
        }
      } finally {
        busy = false;
      }
    }
    const manual = () => void poll();
    untrack(manual);
    let last = Date.now();
    const stop = autoRefresh(5000, () => {
      if (!queue.length && Date.now() - last < 30000) return;
      last = Date.now();
      void poll();
    });
    window.addEventListener("app:refresh", manual);
    return () => {
      stale = true;
      stop();
      window.removeEventListener("app:refresh", manual);
    };
  });
</script>

{#each device.storage as storage, i (i)}
  {@const free = storage.freeBytes}
  {@const total = storage.totalBytes}
  {@const estimate = storage === drive ? projectedStorage(storage, baseline, active) : undefined}
  <div class="storage">
    <div class="row">
      <span>{storage.name}{storage.isDefault ? " · default" : ""}</span>
      {#if total}<span class="muted">{formatBytes(total)} total</span>{/if}
    </div>
    {#if total && total > 0 && free != null && free >= 0}
      <div class="progress capacity" aria-hidden="true">
        <span style:width={Math.max(0, 100 - (free / total) * 100) + "%"}></span>
        {#if estimate}<span
            class="reserved"
            style:width={Math.min(100, (estimate.additional / total) * 100) + "%"}
          ></span>{/if}
      </div>
    {/if}
    {#if free != null && free >= 0}
      <div class="row">
        <span class="muted">Reported free · {formatBytes(free)}</span>
        {#if estimate}
          <span
            class="estimate"
            class:low={estimate.after >= 0 && estimate.after < 10e9}
            class:short={estimate.after < 0}
          >
            After install (est.) · {estimate.after < 0
              ? formatBytes(-estimate.after) + " short"
              : formatBytes(estimate.after) + " free"}
          </span>
        {/if}
      </div>
      {#if estimate && (estimate.uncertain || device.storage.length > 1)}
        <small>
          {[
            device.storage.length > 1 ? "Assumes the default drive" : null,
            estimate.uncertain ? "Assumes no space reserved yet" : null,
          ]
            .filter(Boolean)
            .join(" · ")}
        </small>
      {/if}
    {/if}
  </div>
{/each}
{#if featured}
  <button class="transfer" onclick={open} title="Open download queue">
    <span class="cover"><Cover src={cover ?? artwork} placeholder="download" /></span>
    <span class="detail">
      <strong>
        {featured.name}{#if queued}
          · +{queued} queued{/if}
      </strong>
      <span class="muted">{installStatusText(featured)}{eta ? " · " + eta : ""}</span>
      {#if featured.progress != null}<span class="progress">
          <span style:width={Math.max(0, Math.min(1, featured.progress)) * 100 + "%"}></span>
        </span>{/if}
    </span>
    <Icon name="chevron" size={16} />
  </button>
{:else if failed}
  <button class="link" onclick={open}>Queue unavailable · Open Manage games</button>
{/if}

<style>
  .storage,
  .detail {
    display: flex;
    flex-direction: column;
    gap: 5px;
    font-size: 13px;
    min-width: 0;
  }
  .row {
    display: flex;
    justify-content: space-between;
    gap: 4px 10px;
    flex-wrap: wrap;
  }
  .muted,
  small {
    color: var(--muted);
  }
  small {
    font-size: 12px;
  }
  .capacity {
    display: flex;
    height: 6px;
  }
  .capacity .reserved {
    background: #96df88;
  }
  .estimate {
    color: #96df88;
    font-weight: 600;
  }
  .low {
    color: var(--gold);
  }
  .short {
    color: #ff8585;
  }
  .transfer {
    display: flex;
    gap: 10px;
    align-items: center;
    text-align: left;
    background: var(--raised);
    border: 0;
    border-radius: var(--radius);
    padding: 10px;
    cursor: pointer;
    color: var(--text);
  }
  .transfer:hover {
    background: var(--hover);
  }
  .cover {
    position: relative;
    width: 44px;
    height: 44px;
    flex: none;
    overflow: hidden;
    border-radius: var(--radius);
  }
  .detail {
    flex: 1;
  }
  strong {
    font-size: 14px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .detail .progress {
    display: block;
    background: var(--bg);
  }
</style>
