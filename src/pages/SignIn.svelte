<script lang="ts">
  import { app } from "../lib/state.svelte";
</script>

<section class="signin">
  <div class="glow" aria-hidden="true"></div>
  <svg viewBox="0 0 64 64" width="96" height="96" aria-hidden="true">
    <defs>
      <linearGradient id="hero-g" x1="0" y1="0" x2="1" y2="1">
        <stop offset="0" stop-color="#5ee05e" />
        <stop offset="1" stop-color="#0e7a0e" />
      </linearGradient>
    </defs>
    <path
      d="M42.2 21.8A14.4 14.4 0 1 0 46.4 32H35.8"
      fill="none"
      stroke="url(#hero-g)"
      stroke-width="8"
      stroke-linecap="round"
      stroke-linejoin="round"
    />
  </svg>
  <h1>Greenroom</h1>
  <p class="tagline">Your Xbox library, captures and achievements on Mac, Linux and Steam Deck.</p>
  <button class="btn primary big" data-autofocus onclick={() => app.signIn()} disabled={app.signingIn}>
    {#if app.signingIn}<span class="spinner small"></span> Waiting for Microsoft…{:else}Sign in with Microsoft{/if}
  </button>
  <p class="fine">
    Signs in the same way as the Xbox mobile app. Unofficial and not affiliated with Microsoft; the sign-in
    can break if Microsoft changes it.
  </p>
</section>

<style>
  .signin {
    position: relative;
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 14px;
    text-align: center;
    padding: 40px;
    overflow: hidden;
  }
  .glow {
    position: absolute;
    width: 720px;
    height: 720px;
    border-radius: 50%;
    background: radial-gradient(circle, rgba(16, 124, 16, 0.35), transparent 65%);
    top: 50%;
    left: 50%;
    transform: translate(-50%, -58%);
    pointer-events: none;
  }
  svg {
    position: relative;
    filter: drop-shadow(0 0 24px rgba(63, 196, 63, 0.55));
  }
  h1 {
    position: relative;
    margin: 0;
    font-size: 44px;
    font-weight: 800;
    letter-spacing: -0.03em;
  }
  .tagline {
    position: relative;
    margin: 0 0 12px;
    color: var(--muted);
    font-size: 17px;
    max-width: 480px;
  }
  .big {
    position: relative;
    height: 50px;
    padding: 0 28px;
    font-size: 16px;
    border-radius: 12px;
  }
  .spinner.small {
    width: 16px;
    height: 16px;
    border-width: 2px;
  }
  .fine {
    position: relative;
    margin-top: 10px;
    max-width: 440px;
    font-size: 12px;
    color: var(--faint);
  }
</style>
