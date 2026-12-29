<script lang="ts">
  import BackupSettings from "../components/BackupSettings.svelte";
  import { onMount, tick } from "svelte";
  import ControlsEditor from "../components/ControlsEditor.svelte";
  import Icon from "../components/Icon.svelte";
  import PageHeader from "../components/PageHeader.svelte";
  import { openFolder } from "../lib/actions";
  import { api, demoMode, type Settings } from "../lib/api";
  import { archive, isActive } from "../lib/archive.svelte";
  import { games } from "../lib/games.svelte";
  import { marketLabel, STORE_MARKETS } from "../lib/markets";
  import { updates } from "../lib/updates.svelte";
  import { app } from "../lib/state.svelte";

  let settings = $state<Settings | null>(null);
  let busy = $state(false);
  let confirmSignOut = $state(false);

  async function run<T>(action: () => Promise<T>, done?: (value: T) => void) {
    busy = true;
    try {
      const result = await action();
      done?.(result);
    } catch (error) {
      app.fail(error);
    } finally {
      busy = false;
    }
  }

  const chooseFolder = () =>
    run(api.chooseDownloadDirectory, (next) => {
      if (next) {
        settings = next;
        app.notify("Download folder changed.");
      }
    });
  const resetFolder = () =>
    run(api.resetDownloadDirectory, (next) => {
      settings = next;
      app.notify("Downloads go to your Downloads folder.");
    });
  const changeMarket = (event: Event) => {
    const market = (event.currentTarget as HTMLSelectElement).value;
    if (!market || market === settings?.storeMarket) return;
    void run(
      () => api.setStoreMarket(market),
      (next) => {
        settings = next;
        games.resetCatalog();
        app.notify(`Store region set to ${marketLabel(next.storeMarket)}.`);
      },
    );
  };
  const setBackground = (enabled: boolean) =>
    run(
      () => api.setBackground(enabled),
      (next) => (settings = next),
    );
  const setAutostart = (enabled: boolean) =>
    run(
      () => api.setAutostart(enabled),
      (next) => (settings = next),
    );
  async function quit() {
    const active = [...archive.jobs.values()].filter(isActive).length;
    if (
      active &&
      !(await app.confirm({
        title: "Quit Greenroom?",
        body: `${active === 1 ? "1 download" : `${active} downloads`} will stop. Backups continue when you open Greenroom again.`,
        action: "Quit",
      }))
    )
      return;
    await run(api.quit);
  }
  const copyLog = () => run(api.copyRedactedLog, (lines) => app.notify(`Copied ${lines} log lines.`));

  async function signOut() {
    if (!confirmSignOut) {
      confirmSignOut = true;
      setTimeout(() => (confirmSignOut = false), 4000);
      return;
    }
    await app.signOut();
  }

  onMount(() => {
    api
      .settings()
      .then((s) => (settings = s))
      .catch((error) => app.fail(error));
    if (app.focusSection === "controls") {
      app.focusSection = null;
      void tick().then(() => document.getElementById("controls")?.scrollIntoView({ behavior: "smooth" }));
    }
  });
</script>

{#snippet toggle(label: string, on: boolean | undefined, change: (on: boolean) => void)}
  <button
    class="btn"
    class:primary={on}
    role="switch"
    aria-checked={!!on}
    aria-label={label}
    disabled={busy || on === undefined}
    onclick={() => change(!on)}
  >
    {on ? "On" : "Off"}
  </button>
{/snippet}

<PageHeader title="Settings" />

<div class="sections">
  <section>
    <h2>Account</h2>
    <div class="account">
      <div class="pic">
        {#if app.profile?.gamerpic}<img src={app.profile.gamerpic} alt="" />{:else}<Icon
            name="games"
            size={26}
          />{/if}
      </div>
      <div class="who">
        <strong>{app.profile?.gamertag ?? app.account?.gamertag ?? "Xbox profile"}</strong>
        {#if app.profile?.gamerscore != null}
          <span class="gold">{app.profile.gamerscore.toLocaleString("en-US")} G</span>
        {/if}
      </div>
      <button class="btn" class:danger={confirmSignOut} onclick={signOut}>
        <Icon name="logout" size={17} />
        {confirmSignOut ? "Click again to sign out" : "Sign out"}
      </button>
    </div>
  </section>

  <section>
    <h2>Downloads</h2>
    {#if demoMode}<p class="hint">
        Transfers stay in memory until you reload. Open a saved capture and choose Export sample to save it in
        your browser.
      </p>{:else}
      <p class="hint">Clips and screenshots are saved here.</p>
      <div class="path">
        <Icon name="folder" size={18} />
        <code title={settings?.downloadDirectory}>{settings?.downloadDirectory ?? "…"}</code>
      </div>
      <div class="actions">
        <button class="btn" onclick={chooseFolder} disabled={busy}>Change…</button>
        {#if settings?.customDownloadDirectory}
          <button class="btn" onclick={resetFolder} disabled={busy}>Use Downloads</button>
        {/if}
        <button class="btn" onclick={() => openFolder(false)}>Open folder</button>
      </div>
    {/if}
    <BackupSettings background={settings?.background ?? false}>
      {#snippet folder()}
        {#if !demoMode && settings}
          {@const destination = settings.backupDirectory ?? settings.downloadDirectory}
          <p class="hint">
            Automatic backups and Back up now save here. Manual downloads use the folder above.
          </p>
          <div class="path">
            <Icon name="folder" size={18} /><code title={destination}>{destination}</code>
          </div>
          <div class="actions">
            <button
              class="btn"
              disabled={busy}
              onclick={() =>
                run(api.chooseBackupDirectory, (next) => {
                  if (next) settings = next;
                })}
            >
              Choose backup folder…
            </button>
            {#if settings.backupDirectory}<button
                class="btn"
                disabled={busy}
                onclick={() => run(api.resetBackupDirectory, (next) => (settings = next))}
              >
                Use download folder
              </button>{/if}
            <button class="btn" onclick={() => openFolder(true)}>Open folder</button>
          </div>
        {/if}
      {/snippet}
    </BackupSettings>
  </section>

  <section>
    <h2>Background</h2>
    <div class="switch">
      <div>
        <strong>Keep running when the window is closed</strong>
        <p class="hint">
          Greenroom stays in the menu bar or system tray and keeps saving captures. Open or quit it there.
        </p>
      </div>
      {@render toggle("Keep running when the window is closed", settings?.background, setBackground)}
    </div>
    {#if settings?.background}
      <div class="switch">
        <div>
          <strong>Start at login</strong>
          <p class="hint">Start in the background, without a window.</p>
        </div>
        {@render toggle("Start at login", settings.autostart, setAutostart)}
      </div>
      {#if !demoMode}
        <button class="btn" onclick={quit} disabled={busy}>
          <Icon name="power" size={17} /> Quit Greenroom
        </button>
      {/if}
    {/if}
  </section>

  <section>
    <h2>Store &amp; Game Pass</h2>
    <p class="hint">Region used for Game Pass lists and Microsoft Store search.</p>
    <div class="field">
      <select
        class="select market-select"
        aria-label="Store region"
        value={settings?.storeMarket ?? "US"}
        disabled={busy || !settings}
        onchange={changeMarket}
      >
        {#each STORE_MARKETS as option (option.code)}
          <option value={option.code}>{option.label} ({option.code})</option>
        {/each}
      </select>
    </div>
  </section>

  <section id="controls">
    <h2>Controls</h2>
    <ControlsEditor />
  </section>

  {#if !demoMode}<section>
      <h2>Diagnostics</h2>
      <p class="hint">
        Greenroom keeps a small local debug log. Tokens, codes, signatures and cookies are redacted. Attach it
        to bug reports.
      </p>
      <div class="actions">
        <button class="btn" onclick={() => run(api.revealLog)} disabled={busy}>
          <Icon name="folder" size={17} /> Reveal Log
        </button>
        <button class="btn" onclick={copyLog} disabled={busy}>
          <Icon name="copy" size={17} /> Copy Redacted Log
        </button>
      </div>
    </section>
  {/if}
  <section>
    <h2>Privacy</h2>
    <p class="hint">
      Your sign-in is stored only on this device, in files readable by your user alone. Greenroom talks to
      Microsoft and Xbox services directly; nothing is sent anywhere else.
    </p>
    {#if settings}
      <div class="path"><Icon name="lock" size={18} /><code>{settings.dataDirectory}</code></div>
    {/if}
  </section>

  {#if updates.enabled}
    <section>
      <h2>Updates</h2>
      <p class="hint" role="status">{updates.message}</p>
      {#if updates.available}
        {#if updates.available.body}
          <details>
            <summary>Release notes</summary>
            <p class="notes">{updates.available.body}</p>
          </details>
        {/if}
        <button class="btn primary" disabled={updates.busy} onclick={() => updates.install()}>
          Update and restart
        </button>
      {:else if !updates.manual}
        <button class="btn" disabled={updates.busy} onclick={() => updates.refresh()}>
          Check for updates
        </button>
      {/if}
      <a href="https://github.com/7splay/greenroom/releases/latest" target="_blank" rel="noreferrer">
        View latest release
      </a>
    </section>
  {/if}

  <section>
    <h2>About</h2>
    <p class="about">
      <strong>Greenroom {settings ? `v${settings.version}` : ""}</strong><br />
      The unofficial Xbox app for Mac, Linux and Steam Deck.
    </p>
    <p class="hint">Greenroom is not affiliated with or endorsed by Microsoft or Xbox.</p>
  </section>
</div>

<style>
  summary {
    cursor: pointer;
  }
  details {
    margin: 12px 0;
  }
  .notes {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    max-height: 12rem;
    overflow: auto;
  }
  .btn + a {
    margin-left: 12px;
  }
  .sections {
    display: flex;
    flex-direction: column;
    gap: 14px;
    max-width: 860px;
    padding: 4px var(--gutter) 40px;
  }
  section {
    padding: 18px 20px;
    border-radius: var(--radius);
    background: var(--surface);
  }
  h2 {
    margin: 0 0 10px;
    font-size: 16px;
    font-weight: 600;
  }
  .hint {
    margin: 0 0 12px;
    color: var(--muted);
    font-size: 14px;
  }
  .hint:last-child {
    margin-bottom: 0;
  }
  .switch {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin-bottom: 12px;
  }
  .switch:last-child {
    margin-bottom: 0;
  }
  .switch .hint {
    margin: 4px 0 0;
    font-size: 13px;
  }
  .account {
    display: flex;
    align-items: center;
    gap: 14px;
  }
  .pic {
    width: 56px;
    height: 56px;
    border-radius: 50%;
    overflow: hidden;
    display: grid;
    place-items: center;
    background: var(--raised);
  }
  .pic img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .who {
    flex: 1;
    display: flex;
    flex-direction: column;
  }
  .gold {
    color: var(--gold);
    font-weight: 700;
  }
  .path:last-child {
    margin-bottom: 0;
  }
  .path {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-bottom: 12px;
    color: var(--muted);
  }
  code {
    padding: 6px 10px;
    border-radius: 8px;
    background: var(--raised);
    color: var(--text);
    font-size: 13px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .field {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .market-select {
    min-width: 260px;
    cursor: pointer;
  }
  .market-select:disabled {
    opacity: 0.6;
    cursor: default;
  }
  .about {
    margin: 0 0 10px;
  }
</style>
