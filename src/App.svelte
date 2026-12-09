<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";

  type Account = { xuid: string; gamertag: string | null };

  let account = $state<Account | null>(null);
  let error = $state("");
  let busy = $state(false);

  invoke<Account | null>("restore").then((a) => (account = a));

  async function signIn() {
    busy = true;
    error = "";
    try {
      account = await invoke<Account>("sign_in");
    } catch (e) {
      error = (e as { message?: string }).message ?? String(e);
    } finally {
      busy = false;
    }
  }
</script>

<main>
  <h1>Greenroom</h1>
  {#if account}
    <p>Signed in as {account.gamertag ?? account.xuid}</p>
  {:else}
    <button onclick={signIn} disabled={busy}>
      {busy ? "Waiting for Microsoft…" : "Sign in with Microsoft"}
    </button>
  {/if}
  {#if error}<p class="error">{error}</p>{/if}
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
  button {
    cursor: pointer;
  }
  .error {
    color: #ff8a80;
  }
</style>
