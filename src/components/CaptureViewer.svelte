<script lang="ts">
  import { onMount } from "svelte";
  import { fade, scale } from "svelte/transition";
  import { api, type Capture } from "../lib/api";
  import { copyLink, download, fresh, reveal, share } from "../lib/actions";
  import { formatDate, safeUrl } from "../lib/format";
  import { app } from "../lib/state.svelte";
  import Icon from "./Icon.svelte";

  let { item, onclose, ongame }: { item: Capture; onclose: () => void; ongame?: (item: Capture) => void } =
    $props();

  let current = $state<Capture | null>(null);
  let failed = $state("");
  let busy = $state(false);

  onMount(() => {
    void api.log(`viewer opened kind=${item.kind} media=${safeUrl(item.media)}`);
    fresh(item)
      .then((c) => (current = c))
      .catch((e) => {
        app.fail(e);
        onclose();
      });
    return app.registerBack(() => {
      onclose();
      return true;
    });
  });

  function videoError(event: Event) {
    const media = (event.currentTarget as HTMLVideoElement).error;
    void api.log(`playback FAILED code=${media?.code ?? "-"} url=${safeUrl(current?.media)}`);
    failed =
      "This clip can't play here. Download it instead. On Linux, install the GStreamer H.264 plugins (gst-libav, gst-plugins-good).";
  }

  async function run(action: (c: Capture) => Promise<unknown>) {
    busy = true;
    try {
      await action(current ?? item);
    } finally {
      busy = false;
    }
  }
</script>

<div
  class="backdrop"
  data-modal
  role="dialog"
  aria-modal="true"
  aria-label={item.titleName}
  transition:fade={{ duration: 140 }}
>
  <button class="scrim" aria-label="Close" tabindex="-1" onclick={onclose}></button>
  <div class="sheet" transition:scale={{ start: 0.96, duration: 160 }}>
    <div class="media">
      {#if !current}
        <div class="spinner"></div>
      {:else if failed}
        <p class="failed"><Icon name="alert" /> {failed}</p>
      {:else if current.kind === "clip" && current.media}
        <!-- svelte-ignore a11y_media_has_caption -->
        <video
          src={current.media}
          poster={current.thumbnail ?? undefined}
          controls
          autoplay
          playsinline
          onerror={videoError}
        ></video>
      {:else if current.media}
        <img src={current.media} alt={current.titleName} />
      {/if}
    </div>
    <div class="bar">
      <div class="info">
        {#if ongame}
          <button class="title-link" onclick={() => ongame(item)} title="Open game">{item.titleName}</button>
        {:else}
          <strong>{item.titleName}</strong>
        {/if}
        <span>
          {formatDate(item.date, true)}{item.width && item.height ? ` · ${item.width}×${item.height}` : ""}
        </span>
      </div>
      <div class="actions">
        <button class="btn primary" data-autofocus disabled={busy} onclick={() => run(download)}>
          <Icon name="download" size={18} /> Download
        </button>
        <button class="btn" disabled={busy} onclick={() => run(share)} title="Save and show in folder">
          <Icon name="folder" size={18} /> Share File…
        </button>
        <button class="btn" disabled={busy} onclick={() => run(copyLink)} title="Copy a temporary link">
          <Icon name="link" size={18} /> Copy Link
        </button>
        <button class="btn icon-only" disabled={busy} onclick={() => run(reveal)} title="Show in folder">
          <Icon name="external" size={18} />
        </button>
        <button class="btn icon-only ghost" onclick={onclose} aria-label="Close">
          <Icon name="close" />
        </button>
      </div>
    </div>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 50;
    display: grid;
    place-items: center;
    padding: 28px;
  }
  .scrim {
    position: absolute;
    inset: 0;
    border: 0;
    background: rgba(4, 6, 5, 0.78);
    backdrop-filter: blur(6px);
    -webkit-backdrop-filter: blur(6px);
    cursor: default;
  }
  .sheet {
    position: relative;
    width: min(1100px, 100%);
    max-height: 100%;
    display: flex;
    flex-direction: column;
    border-radius: 16px;
    overflow: hidden;
    background: var(--surface);
    border: 1px solid var(--line);
    box-shadow: 0 30px 80px rgba(0, 0, 0, 0.6);
  }
  .media {
    background: #000;
    display: grid;
    place-items: center;
    min-height: 320px;
    max-height: calc(100vh - 170px);
  }
  video,
  img {
    width: 100%;
    max-height: calc(100vh - 170px);
    object-fit: contain;
    display: block;
  }
  .failed {
    display: flex;
    gap: 10px;
    align-items: center;
    max-width: 520px;
    color: var(--muted);
    padding: 24px;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 14px 16px;
    flex-wrap: wrap;
  }
  .info {
    flex: 1;
    min-width: 200px;
    display: flex;
    flex-direction: column;
  }
  .info span {
    color: var(--muted);
    font-size: 13px;
  }
  .title-link {
    border: 0;
    padding: 0;
    background: none;
    font-weight: 700;
    font-size: 16px;
    text-align: left;
    color: var(--text);
  }
  .title-link:hover {
    color: var(--green-bright);
    text-decoration: underline;
  }
  strong {
    font-size: 16px;
  }
  .actions {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }
</style>
