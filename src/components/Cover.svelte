<script lang="ts">
  import { api } from "../lib/api";
  import { safeUrl } from "../lib/format";
  import Icon, { type IconName } from "./Icon.svelte";

  let {
    src,
    alt = "",
    placeholder = "image",
    fit = "cover",
  }: { src: string | null; alt?: string; placeholder?: IconName; fit?: "cover" | "contain" } = $props();

  let failed = $state(false);
  let loaded = $state(false);

  $effect(() => {
    void src;
    failed = false;
    loaded = false;
  });

  function onError() {
    failed = true;
    void api.log(`image FAILED url=${safeUrl(src)}`);
  }
</script>

<div class="cover" class:loaded>
  {#if src && !failed}
    <img
      {src}
      {alt}
      loading="lazy"
      decoding="async"
      style:object-fit={fit}
      onload={() => (loaded = true)}
      onerror={onError}
    />
  {/if}
  {#if !src || failed || !loaded}
    <div class="placeholder"><Icon name={placeholder} size={28} /></div>
  {/if}
</div>

<style>
  .cover {
    position: absolute;
    inset: 0;
    overflow: hidden;
    background: linear-gradient(160deg, #262b2e, #15181a);
  }
  img {
    width: 100%;
    height: 100%;
    display: block;
    opacity: 0;
    transition: opacity 0.25s;
  }
  .loaded img {
    opacity: 1;
  }
  .placeholder {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    color: rgba(255, 255, 255, 0.22);
  }
</style>
