<script lang="ts">
  import Logo from "../components/Logo.svelte";
  import { app } from "../lib/state.svelte";
</script>

<section class="signin">
  <Logo size={72} />
  <h1>Greenroom</h1>
  <p class="tagline">Your Xbox captures, games and consoles on Mac, Linux and Steam Deck.</p>
  <button class="btn primary big" data-autofocus onclick={() => app.signIn()} disabled={app.signingIn}>
    {#if app.signingIn}<span class="spinner small"></span> Waiting for Microsoft…{:else}Sign in{/if}
  </button>
  <p class="fine">
    Uses your Microsoft account, like the Xbox mobile app. Unofficial and not affiliated with Microsoft.
  </p>
</section>

<style>
  .signin {
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 12px;
    text-align: center;
    padding: 40px;
    background: var(--bg);
  }
  h1 {
    margin: 8px 0 0;
    font-size: 32px;
  }
  .tagline {
    margin: 0 0 16px;
    color: var(--muted);
    font-size: 15px;
    max-width: 440px;
  }
  .big {
    height: 44px;
    min-width: 200px;
    font-size: 15px;
  }
  .spinner.small {
    width: 16px;
    height: 16px;
    border-width: 2px;
    border-color: rgba(255, 255, 255, 0.3);
    border-top-color: #fff;
  }
  .fine {
    margin-top: 8px;
    max-width: 420px;
    font-size: 12px;
    color: var(--faint);
  }
</style>
