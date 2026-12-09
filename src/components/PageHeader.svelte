<script lang="ts">
  import type { Snippet } from "svelte";

  let { title, subtitle, children }: { title: string; subtitle?: string; children?: Snippet } = $props();
</script>

<header>
  <div class="titles">
    <h1>{title}</h1>
    {#if subtitle}<p>{subtitle}</p>{/if}
  </div>
  <div class="tools">{@render children?.()}</div>
</header>

<style>
  header {
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 22px 32px 14px;
    flex-wrap: wrap;
  }
  .titles {
    flex: 1;
    min-width: 180px;
  }
  h1 {
    margin: 0;
    font-size: 28px;
    font-weight: 800;
    letter-spacing: -0.02em;
  }
  p {
    margin: 2px 0 0;
    color: var(--muted);
  }
  .tools {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
</style>
