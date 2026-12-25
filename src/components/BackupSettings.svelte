<script lang="ts">
  import { archive } from "../lib/archive.svelte";
  import type { BackupPreferences } from "../lib/api";
  let { folder }: { folder: import("svelte").Snippet } = $props();
  const prefs = $derived(archive.prefs);
  const enabled = $derived(prefs.since !== null);
</script>

{#if archive.manualOnly}
  <p>Backup history is unavailable. You can still download captures manually.</p>
  <button class="btn" onclick={() => archive.init()}>Retry loading history</button>
{/if}
<fieldset disabled={!archive.ready || archive.manualOnly || archive.saving}>
  <legend>Capture backup</legend>
  {@render folder()}
  <div class="row">
    <div>
      <strong>Back up new captures</strong>
      <p>
        Save new uploads while Greenroom is running. It also checks for missed captures when you reopen the
        app.
      </p>
    </div>
    <button
      class="btn"
      class:primary={enabled}
      role="switch"
      aria-checked={enabled}
      aria-label="Back up new captures"
      onclick={() => archive.configure({ since: enabled ? null : Date.now() })}
    >
      {enabled ? "On" : "Off"}
    </button>
  </div>
  {#if enabled}
    <label>
      Automatically save
      <select
        class="select"
        value={prefs.kind ?? "all"}
        onchange={(e) =>
          archive.configure({
            kind:
              e.currentTarget.value === "all" ? null : (e.currentTarget.value as BackupPreferences["kind"]),
          })}
      >
        <option value="all">Clips and screenshots</option><option value="clip">Clips only</option><option
          value="screenshot"
        >
          Screenshots only
        </option>
      </select>
    </label>
    <label>
      Background check interval
      <select
        class="select"
        value={prefs.minutes}
        onchange={(e) => archive.configure({ minutes: Number(e.currentTarget.value) })}
      >
        {#each [1, 5, 15, 30, 60] as n (n)}<option value={n}>
            {n}
            {n === 1 ? "minute" : "minutes"}
          </option>{/each}
      </select>
    </label>
  {/if}
  <label>
    Organize downloads
    <select
      class="select"
      value={prefs.folders}
      onchange={(e) => archive.configure({ folders: e.currentTarget.value as BackupPreferences["folders"] })}
    >
      <option value="flat">One folder</option><option value="game">By game</option><option value="month">
        By month
      </option><option value="gameMonth">Game / Month</option>
    </select>
  </label>
  <label>
    File names
    <select
      class="select"
      value={prefs.dateFirst ? "date" : "game"}
      onchange={(e) => archive.configure({ dateFirst: e.currentTarget.value === "date" })}
    >
      <option value="game">Game first</option><option value="date">Date first</option>
    </select>
  </label>
  <label>
    Simultaneous downloads
    <select
      class="select"
      value={prefs.parallel}
      onchange={(e) => archive.configure({ parallel: Number(e.currentTarget.value) })}
    >
      {#each [1, 2, 3, 4] as n (n)}<option value={n}>{n}</option>{/each}
    </select>
  </label>
  <label>
    Notify me in Greenroom when downloads finish
    <input
      type="checkbox"
      checked={prefs.notify}
      onchange={(e) => archive.configure({ notify: e.currentTarget.checked })}
    />
  </label>
  <p>
    {archive.files.size} saved locally · Existing files stay in their original folders. For older uploads, open
    Captures and choose Select → Select all → Download selected.
  </p>
  {#if enabled}
    <div class="row">
      <button class="btn" disabled={archive.scanning} onclick={() => archive.scan()}>
        {archive.scanning ? "Checking…" : "Back up now"}
      </button>
      {#if archive.lastCheck}<small>Last checked {new Date(archive.lastCheck).toLocaleString()}</small>{/if}
    </div>
  {/if}
</fieldset>

<style>
  fieldset {
    margin: 18px 0 0;
    padding: 0;
    border: 0;
    min-width: 0;
  }
  legend {
    padding: 0;
    font-size: 16px;
    font-weight: 600;
  }
  .row,
  label {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 9px 0;
    flex-wrap: wrap;
  }
  label {
    border-top: 1px solid var(--line);
    font-size: 14px;
  }
  .row div {
    flex: 1;
  }
  p,
  small {
    font-size: 13px;
    color: var(--muted);
    margin: 4px 0;
  }
  input,
  select {
    cursor: pointer;
    accent-color: var(--green);
  }
  input {
    width: 18px;
    height: 18px;
  }
  select {
    min-width: 200px;
  }
</style>
