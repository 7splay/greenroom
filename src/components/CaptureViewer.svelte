<script lang="ts">
  import { archive, isActive, progressText } from "../lib/archive.svelte";
  import { onMount } from "svelte";
  import { fade, scale } from "svelte/transition";
  import { api, demoMode, type Capture } from "../lib/api";
  import { copyImage, copyLink, download, fresh, isDownloaded, openElsewhere, reveal } from "../lib/actions";
  import { dragOut } from "../lib/drag";
  import { formatDate, safeUrl } from "../lib/format";
  import { app } from "../lib/state.svelte";
  import Icon from "./Icon.svelte";

  let {
    item,
    saved = false,
    onclose,
    ongame,
    ondelete,
  }: {
    item: Capture;
    /** Shows the file, not what Xbox has. */
    saved?: boolean;
    onclose: () => void;
    ongame?: (item: Capture) => void;
    ondelete?: (item: Capture) => void;
  } = $props();

  const details = $derived(
    [
      formatDate(item.date, true),
      item.width && item.height ? `${item.width}×${item.height}` : null,
      item.device,
      item.views != null ? `${item.views} ${item.views === 1 ? "view" : "views"}` : null,
      item.likes ? `${item.likes} ${item.likes === 1 ? "like" : "likes"}` : null,
    ]
      .filter(Boolean)
      .join(" · "),
  );

  let current = $state<Capture | null>(null);
  let failed = $state("");
  const transfer = $derived(archive.jobs.get(item.id));
  const saving = $derived(isActive(transfer));
  // Not for videos, where it would get in the way of the time slider.
  const onmousedown = demoMode ? undefined : (event: MouseEvent) => dragOut(event, item);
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
    failed = saved
      ? "This clip can't play here."
      : "This clip can't play here. Download it instead. On Linux, install the GStreamer H.264 plugins (gst-libav, gst-plugins-good).";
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
        <div class="failed">
          <Icon name="alert" />
          <p>{failed}</p>
          {#if isDownloaded(item) && !demoMode}
            <button class="btn" onclick={() => openElsewhere(item)}>Open in video player</button>
          {/if}
        </div>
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
        <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
        <img src={current.media} alt={current.titleName} draggable="false" {onmousedown} />
      {/if}
    </div>
    <div class="bar">
      <div class="info">
        {#if ongame}
          <button class="title-link" onclick={() => ongame(item)} title="Open game">{item.titleName}</button>
        {:else}
          <strong>{item.titleName}</strong>
        {/if}
        <span>{details}</span>
        {#if item.state || item.restricted}
          <span class="status">
            {#if item.state}<span class="chip warn">
                {item.state === "PendingUpload" ? "Still uploading" : item.state}
              </span>{/if}
            {#if item.restricted}<span class="chip warn">Restricted by Xbox</span>{/if}
          </span>
        {/if}
      </div>
      <div class="actions">
        <button
          class="btn primary"
          data-autofocus
          disabled={busy || saving || !archive.ready}
          onclick={() => {
            if (isDownloaded(item)) void run(reveal);
            else void download(current ?? item);
          }}
        >
          <Icon name="download" size={18} />
          {transfer && saving
            ? progressText(transfer)
            : isDownloaded(item)
              ? demoMode
                ? "Export sample"
                : "Show in folder"
              : demoMode
                ? "Simulate download"
                : "Download"}
        </button>
        {#if item.kind === "screenshot"}
          <button class="btn" disabled={busy} onclick={() => run(copyImage)}>
            <Icon name="copy" size={18} /> Copy image
          </button>
        {/if}
        {#if !demoMode}
          {#if !isDownloaded(item)}
            <button
              class="btn"
              disabled={busy || saving || !archive.ready}
              onclick={() => run(reveal)}
              title="Save and show in folder"
            >
              <Icon name="folder" size={18} /> Share File…
            </button>
          {/if}
          {#if !saved}
            <button class="btn" disabled={busy} onclick={() => run(copyLink)} title="Copy a temporary link">
              <Icon name="link" size={18} /> Copy Link
            </button>
          {/if}
        {/if}
        {#if ondelete}
          <button
            class="btn icon-only"
            disabled={busy}
            onclick={() => ondelete(item)}
            title="Delete from Xbox"
          >
            <Icon name="trash" size={18} />
          </button>
        {/if}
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
    background: rgba(0, 0, 0, 0.85);
    cursor: default;
  }
  .sheet {
    position: relative;
    width: min(1100px, 100%);
    max-height: 100%;
    display: flex;
    flex-direction: column;
    border-radius: var(--radius);
    overflow: hidden;
    background: var(--surface);
  }
  .media {
    background: #000;
    display: grid;
    place-items: center;
    min-height: 320px;
    max-height: calc(100vh - 220px);
  }
  video,
  img {
    width: 100%;
    max-height: calc(100vh - 220px);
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
    font-weight: 600;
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
    font-weight: 600;
  }
  .status {
    display: flex;
    gap: 6px;
    margin-top: 4px;
  }
  .actions {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }
</style>
