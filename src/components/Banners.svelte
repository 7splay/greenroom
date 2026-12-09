<script lang="ts">
  import { fly } from "svelte/transition";
  import { app } from "../lib/state.svelte";
  import Icon from "./Icon.svelte";
</script>

<div class="banners" aria-live="polite">
  {#each app.banners as banner (banner.id)}
    <div
      class="banner {banner.kind}"
      role={banner.kind === "error" ? "alert" : "status"}
      transition:fly={{ y: -12, duration: 180 }}
    >
      <Icon name={banner.kind === "error" ? "alert" : "check"} />
      <p>{banner.text}</p>
      <button class="close" aria-label="Dismiss" onclick={() => app.dismiss(banner.id)}>
        <Icon name="close" size={16} />
      </button>
    </div>
  {/each}
</div>

<style>
  .banners {
    position: absolute;
    top: 14px;
    left: 50%;
    transform: translateX(-50%);
    z-index: 40;
    width: min(640px, calc(100% - 48px));
    display: flex;
    flex-direction: column;
    gap: 8px;
    pointer-events: none;
  }
  .banner {
    pointer-events: auto;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 10px 10px 14px;
    border-radius: 12px;
    background: rgba(28, 32, 30, 0.92);
    backdrop-filter: blur(16px);
    -webkit-backdrop-filter: blur(16px);
    border: 1px solid var(--line);
    box-shadow: 0 12px 40px rgba(0, 0, 0, 0.45);
  }
  .banner.success {
    border-color: rgba(63, 196, 63, 0.5);
  }
  .banner.success :global(.icon) {
    color: var(--green-bright);
  }
  .banner.error {
    border-color: rgba(255, 107, 107, 0.55);
  }
  .banner.error > :global(.icon) {
    color: var(--danger);
  }
  p {
    margin: 0;
    flex: 1;
    white-space: pre-line;
  }
  .close {
    border: 0;
    background: transparent;
    color: var(--muted);
    border-radius: 8px;
    width: 30px;
    height: 30px;
    display: grid;
    place-items: center;
  }
  .close:hover {
    background: rgba(255, 255, 255, 0.08);
    color: var(--text);
  }
</style>
