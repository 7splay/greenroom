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
      transition:fly={{ y: -8, duration: 150 }}
    >
      <Icon name={banner.kind === "error" ? "alert" : "check"} size={18} />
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
    top: 12px;
    left: 50%;
    transform: translateX(-50%);
    z-index: 60;
    width: min(620px, calc(100% - 48px));
    display: flex;
    flex-direction: column;
    gap: 6px;
    pointer-events: none;
  }
  .banner {
    pointer-events: auto;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px 8px 8px 14px;
    border-radius: var(--radius);
    background: var(--raised);
    border-left: 4px solid var(--green);
  }
  .banner.error {
    border-left-color: var(--danger);
  }
  .banner.success :global(.icon) {
    color: var(--green-bright);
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
    border-radius: 2px;
    width: 30px;
    height: 30px;
    display: grid;
    place-items: center;
  }
  .close:hover {
    background: var(--hover);
    color: var(--text);
  }
</style>
