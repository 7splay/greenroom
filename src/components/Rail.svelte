<script lang="ts">
  import { app, SECTIONS, type Section } from "../lib/state.svelte";
  import Icon, { type IconName } from "./Icon.svelte";
  import Logo from "./Logo.svelte";

  const ITEMS: Record<Section, { label: string; icon: IconName; key: string }> = {
    captures: { label: "Captures", icon: "captures", key: "1" },
    games: { label: "Games", icon: "games", key: "2" },
    consoles: { label: "Consoles", icon: "consoles", key: "3" },
    settings: { label: "Settings", icon: "settings", key: "4" },
  };

  const name = $derived(app.profile?.gamertag ?? app.account?.gamertag ?? "Player");
  const initial = $derived(name.slice(0, 1).toUpperCase());
  let picFailed = $state(false);
</script>

<nav class="rail" aria-label="Sections">
  <div class="brand">
    <span class="mark"><Logo size={26} /></span>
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
        <span class="score">{app.profile.gamerscore.toLocaleString("en-US")} G</span>
      {/if}
    </div>
  </div>

  <ul>
    {#each SECTIONS as section (section)}
      {@const item = ITEMS[section]}
      <li>
        <button
          class:active={app.section === section}
          aria-current={app.section === section ? "page" : undefined}
          onclick={() => app.go(section)}
          title={`${item.label} (Ctrl+${item.key})`}
        >
          <Icon name={item.icon} size={22} />
          <span class="label">{item.label}</span>
        </button>
      </li>
    {/each}
  </ul>

  <div class="foot label">Unofficial. Not affiliated with Microsoft.</div>
</nav>

<style>
  .rail {
    position: absolute;
    inset: 0 auto 0 0;
    z-index: 30;
    width: var(--rail);
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 16px 0;
    overflow: hidden;
    background: #161616;
    border-right: 1px solid var(--line);
    transition: width 0.16s ease-out;
  }
  .rail:hover,
  .rail:has(:focus-visible) {
    width: 232px;
  }
  .label {
    opacity: 0;
    max-width: 0;
    overflow: hidden;
    transition:
      opacity 0.12s,
      max-width 0.16s ease-out;
    white-space: nowrap;
  }
  .rail:hover .label,
  .rail:has(:focus-visible) .label {
    opacity: 1;
    max-width: 14rem;
  }
  .brand,
  .profile {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 0 18px;
  }
  .brand {
    height: 36px;
  }
  .mark {
    flex: none;
    width: 36px;
    display: grid;
    place-items: center;
  }
  .wordmark {
    font-weight: 700;
    font-size: 17px;
  }
  .profile {
    padding-top: 6px;
    padding-bottom: 10px;
    border-bottom: 1px solid var(--line);
  }
  .avatar {
    flex: none;
    width: 36px;
    height: 36px;
    border-radius: 50%;
    overflow: hidden;
    background: var(--raised);
  }
  .avatar img,
  .avatar span {
    width: 100%;
    height: 100%;
    display: grid;
    place-items: center;
    object-fit: cover;
    font-weight: 700;
  }
  .who {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .who strong {
    font-size: 14px;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .score {
    color: var(--muted);
    font-size: 12px;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
  }
  li button {
    position: relative;
    width: 100%;
    height: 48px;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 0;
    padding: 0;
    border: 0;
    background: transparent;
    color: var(--muted);
    font-weight: 600;
    font-size: 14px;
  }
  .rail:hover li button,
  .rail:has(:focus-visible) li button {
    justify-content: flex-start;
    gap: 18px;
    padding: 0 25px;
  }
  li button:hover {
    background: var(--raised);
    color: var(--text);
  }
  li button.active {
    color: var(--text);
    background: var(--raised);
  }
  li button.active::before {
    content: "";
    position: absolute;
    left: 0;
    top: 8px;
    bottom: 8px;
    width: 3px;
    background: var(--green);
  }
  li button:focus-visible {
    outline-offset: -3px;
  }
  .foot {
    margin-top: auto;
    padding: 0 18px;
    font-size: 11px;
    color: var(--faint);
  }
</style>
