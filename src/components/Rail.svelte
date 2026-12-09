<script lang="ts">
  import { app, SECTIONS, type Section } from "../lib/state.svelte";
  import Icon, { type IconName } from "./Icon.svelte";

  const ITEMS: Record<Section, { label: string; icon: IconName; key: string }> = {
    captures: { label: "Captures", icon: "captures", key: "1" },
    games: { label: "Games", icon: "games", key: "2" },
    consoles: { label: "Consoles", icon: "consoles", key: "3" },
    settings: { label: "Settings", icon: "settings", key: "4" },
  };

  const active = $derived(SECTIONS.indexOf(app.section));
  const name = $derived(app.profile?.gamertag ?? app.account?.gamertag ?? "Player");
  const initial = $derived(name.slice(0, 1).toUpperCase());
  let picFailed = $state(false);
</script>

<nav class="rail" aria-label="Sections">
  <div class="brand">
    <svg viewBox="0 0 64 64" width="34" height="34" aria-hidden="true">
      <defs>
        <linearGradient id="rail-g" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stop-color="#5ee05e" />
          <stop offset="1" stop-color="#0e7a0e" />
        </linearGradient>
      </defs>
      <path
        d="M42.2 21.8A14.4 14.4 0 1 0 46.4 32H35.8"
        fill="none"
        stroke="url(#rail-g)"
        stroke-width="8"
        stroke-linecap="round"
        stroke-linejoin="round"
      />
    </svg>
    <span class="label wordmark">Greenroom</span>
  </div>

  <div class="profile" title={name}>
    <div class="avatar">
      {#if app.profile?.gamerpic && !picFailed}
        <img src={app.profile.gamerpic} alt="" onerror={() => (picFailed = true)} />
      {:else}
        <span>{initial}</span>
      {/if}
    </div>
    <div class="label who">
      <strong>{name}</strong>
      {#if app.profile?.gamerscore != null}
        <span class="score"><b>G</b> {app.profile.gamerscore.toLocaleString("en-US")}</span>
      {/if}
    </div>
  </div>

  <ul style={`--active:${active}`}>
    <span class="indicator" aria-hidden="true"></span>
    {#each SECTIONS as section (section)}
      {@const item = ITEMS[section]}
      <li>
        <button
          class:active={app.section === section}
          aria-current={app.section === section ? "page" : undefined}
          onclick={() => app.go(section)}
          title={`${item.label} (Ctrl+${item.key})`}
        >
          <Icon name={item.icon} size={24} stroke={2.4} />
          <span class="label">{item.label}</span>
        </button>
      </li>
    {/each}
  </ul>

  <div class="foot label">Unofficial · not affiliated with Microsoft</div>
</nav>

<style>
  .rail {
    position: absolute;
    inset: 0 auto 0 0;
    z-index: 30;
    width: var(--rail);
    display: flex;
    flex-direction: column;
    gap: 18px;
    padding: 18px 14px;
    overflow: hidden;
    background:
      radial-gradient(120% 60% at 0% 0%, rgba(16, 124, 16, 0.35), transparent 60%),
      repeating-linear-gradient(135deg, rgba(255, 255, 255, 0.025) 0 2px, transparent 2px 9px),
      linear-gradient(180deg, #141816, #0b0d0c);
    border-right: 1px solid rgba(63, 196, 63, 0.18);
    transition:
      width 0.22s cubic-bezier(0.2, 0.8, 0.2, 1),
      box-shadow 0.22s;
  }
  .rail:hover,
  .rail:focus-within {
    width: 248px;
    box-shadow: 24px 0 60px rgba(0, 0, 0, 0.55);
  }
  .label {
    opacity: 0;
    transform: translateX(-6px);
    transition:
      opacity 0.15s,
      transform 0.2s;
    white-space: nowrap;
  }
  .rail:hover .label,
  .rail:focus-within .label {
    opacity: 1;
    transform: none;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 12px;
    padding-left: 8px;
    height: 40px;
  }
  .brand svg {
    flex: none;
    filter: drop-shadow(0 0 10px rgba(63, 196, 63, 0.5));
  }
  .wordmark {
    font-weight: 800;
    font-size: 19px;
    letter-spacing: -0.02em;
  }

  .profile {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 6px 4px;
    border-radius: 14px;
  }
  .avatar {
    flex: none;
    width: 48px;
    height: 48px;
    border-radius: 50%;
    padding: 3px;
    background: conic-gradient(from 210deg, var(--green-bright), #0b4d0b, var(--green-bright));
    box-shadow: 0 0 18px rgba(63, 196, 63, 0.35);
  }
  .avatar img,
  .avatar span {
    width: 100%;
    height: 100%;
    border-radius: 50%;
    display: grid;
    place-items: center;
    object-fit: cover;
    background: #1d2320;
    font-weight: 800;
    font-size: 18px;
  }
  .who {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .who strong {
    font-size: 15px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .score {
    color: var(--gold);
    font-weight: 700;
    font-size: 13px;
  }
  .score b {
    display: inline-grid;
    place-items: center;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    border: 2px solid currentColor;
    font-size: 9px;
    margin-right: 2px;
  }

  ul {
    --item: 56px;
    --gap: 6px;
    position: relative;
    list-style: none;
    margin: 6px 0 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--gap);
  }
  .indicator {
    position: absolute;
    left: -14px;
    top: 0;
    width: 5px;
    height: var(--item);
    border-radius: 0 6px 6px 0;
    background: var(--green-bright);
    box-shadow:
      0 0 12px var(--green-glow),
      0 0 28px var(--green-glow);
    transform: translateY(calc(var(--active) * (var(--item) + var(--gap))));
    transition: transform 0.28s cubic-bezier(0.3, 1.4, 0.5, 1);
  }
  li button {
    width: 100%;
    height: var(--item);
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 0 16px;
    border: 0;
    border-radius: 14px;
    background: transparent;
    color: var(--muted);
    font-weight: 700;
    font-size: 15px;
    transition:
      background 0.15s,
      color 0.15s;
  }
  li button:hover {
    background: rgba(255, 255, 255, 0.06);
    color: var(--text);
  }
  li button.active {
    color: #fff;
    background: linear-gradient(90deg, rgba(63, 196, 63, 0.28), rgba(63, 196, 63, 0.06));
  }
  li button.active :global(.icon) {
    color: var(--green-bright);
    filter: drop-shadow(0 0 6px var(--green-glow));
  }
  li button:focus-visible {
    outline-offset: -3px;
  }

  .foot {
    margin-top: auto;
    font-size: 11px;
    color: var(--faint);
    padding-left: 6px;
  }
</style>
