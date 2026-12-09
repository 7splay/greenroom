<script lang="ts">
  /** Explicit "Load more" / "Show more" control. Click only — never auto-scroll. */
  let {
    onmore,
    loading = false,
    label = "Load more",
  }: { onmore: () => void; loading?: boolean; label?: string } = $props();
</script>

<div class="more">
  {#if loading}
    <div class="spinner"></div>
  {:else}
    <button class="btn" onclick={onmore}>{label}</button>
  {/if}
</div>
