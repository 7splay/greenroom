<script lang="ts">
  import { getVersion } from "@tauri-apps/api/app";

  let version = $state("");
  getVersion().then((v) => (version = v));
</script>

<main>
  <h1>Greenroom</h1>
  <p>{version}</p>
</main>

<style>
  :global(body) {
    margin: 0;
    background: #111214;
    color: #f2f2f2;
    font-family: system-ui, sans-serif;
  }
  main {
    padding: 48px;
  }
</style>
