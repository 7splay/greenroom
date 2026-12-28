<script lang="ts">
  import { archive } from "../lib/archive.svelte";
  import type { BackupPreferences } from "../lib/api";
  let { folder, background }: { folder: import("svelte").Snippet; background: boolean } = $props();
  const status = $derived(archive.status);
  const prefs = $derived(archive.prefs);
  const enabled = $derived(prefs.since !== null);
</script>

{#if status.manualOnly}
  <p>Backup history is unavailable. You can still download captures manually.</p>
  <button class="btn" onclick={() => archive.init()}>Retry loading history</button>
{/if}
<fieldset disabled={!status.ready || status.manualOnly || archive.saving}>
  <legend>Capture backup</legend>
  {@render folder()}
  <div class="row">
    <div>
      <strong>Back up new captures</strong>
      <p>
        Save new uploads while Greenroom is running{background
          ? ", also without its window"
          : ". To keep saving after you close the window, turn on Background below"}. Missed captures are
        saved when Greenroom starts again.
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
      Check for new captures every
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
    <label>
      <span>
        When I delete a saved file
        <small>Also applies to files you move out of the backup folder.</small>
      </span>
      <select
        class="select"
        value={prefs.restoreDeleted ? "restore" : "leave"}
        onchange={(e) => archive.configure({ restoreDeleted: e.currentTarget.value === "restore" })}
      >
        <option value="leave">Leave it deleted</option>
        <option value="restore">Download it again</option>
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
    Notify me when downloads finish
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
      <button class="btn" disabled={status.checking} onclick={archive.backUpNow}>
        {status.checking ? "Checking…" : "Back up now"}
      </button>
      <small role="status">
        {#if status.problem}Last check failed: {status.problem}
        {:else if status.lastCheck}Last checked {new Date(status.lastCheck).toLocaleString()}{/if}
      </small>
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
  label small {
    display: block;
    margin: 2px 0 0;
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
