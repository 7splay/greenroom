<script lang="ts">
  import { api } from "../lib/api";
  import { safeUrl } from "../lib/format";
  import { warmedImages } from "../lib/images";
  import Icon, { type IconName } from "./Icon.svelte";

  let {
    src,
    alt = "",
    placeholder = "image",
    fit = "cover",
  }: { src: string | null; alt?: string; placeholder?: IconName; fit?: "cover" | "contain" } = $props();

  let failed = $state(false);
  let loaded = $state(false);
  let activeSrc = $state<string | null>(null);

  $effect(() => {
    if (src === activeSrc) return;
    activeSrc = src;
    failed = false;
    loaded = src != null && warmedImages.has(src);
  });

  function onLoad() {
    if (src) warmedImages.add(src);
    loaded = true;
  }

  function onError() {
    failed = true;
    if (src) warmedImages.delete(src);
    void api.log(`image FAILED url=${safeUrl(src)}`);
  }
</script>

<div class="cover">
  {#if src && !failed}
    <img
      class:ready={loaded}
      {src}
      {alt}
      draggable="false"
      loading="lazy"
      decoding="async"
      style:object-fit={fit}
      onload={onLoad}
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
    background: #222;
  }
  img {
    width: 100%;
    height: 100%;
    display: block;
    opacity: 0;
  }
  img.ready {
    opacity: 1;
  }
  .placeholder {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    color: #4a4a4a;
  }
</style>
