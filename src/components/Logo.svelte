<script lang="ts">
  let { size = 32 }: { size?: number } = $props();
</script>

<svg viewBox="0 0 64 64" width={size} height={size} aria-hidden="true">
  <path
    d="M42.2 21.8A14.4 14.4 0 1 0 46.4 32H35.8"
    fill="none"
    stroke="var(--green)"
    stroke-width="8"
    stroke-linecap="square"
    stroke-linejoin="miter"
  />
</svg>
