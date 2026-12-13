<script lang="ts">
  import { onDestroy, tick } from "svelte";
  import {
    ACTION_META,
    CONTROL_ACTIONS,
    CONTROL_GROUPS,
    findConflict,
    formatKeyCode,
    isReservedCode,
    type ControlAction,
  } from "../lib/keymap";
  import { keymap } from "../lib/keymap.svelte";
  import { app } from "../lib/state.svelte";

  type ConflictState = {
    action: ControlAction;
    other: ControlAction;
    code: string;
    mode: "bind" | "reset";
  };

  let capturing = $state<ControlAction | null>(null);
  let conflict = $state<ConflictState | null>(null);
  let saving = $state(false);
  let conflictEl = $state<HTMLDivElement>();
  let cancelConflictBtn = $state<HTMLButtonElement>();
  let unregisterBack: (() => void) | null = null;

  function showConflict(next: ConflictState) {
    conflict = next;
    void tick().then(() => {
      conflictEl?.scrollIntoView({ block: "nearest", behavior: "smooth" });
      cancelConflictBtn?.focus();
    });
  }

  const grouped = CONTROL_GROUPS.map((group) => ({
    ...group,
    actions: CONTROL_ACTIONS.filter((a) => a.group === group.id),
  }));

  const anyModified = $derived(CONTROL_ACTIONS.some((meta) => keymap.bindings[meta.id] !== meta.defaultCode));

  function clearCapture() {
    capturing = null;
    unregisterBack?.();
    unregisterBack = null;
  }

  function startCapture(action: ControlAction) {
    conflict = null;
    capturing = action;
    unregisterBack?.();
    unregisterBack = app.registerBack(() => {
      clearCapture();
      return true;
    });
  }

  async function saveWithReport(work: () => Promise<void>) {
    saving = true;
    try {
      await work();
    } catch (error) {
      app.fail(error);
    } finally {
      saving = false;
    }
  }

  function onWindowKeydown(event: KeyboardEvent) {
    if (!capturing) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.repeat) return;

    if (event.code === "Escape" || event.key === "Escape") {
      clearCapture();
      return;
    }
    if (!event.code || isReservedCode(event.code)) return;

    const target = capturing;
    clearCapture();

    const other = findConflict(keymap.bindings, target, event.code);
    if (other) {
      showConflict({ action: target, other, code: event.code, mode: "bind" });
      return;
    }
    void saveWithReport(() => keymap.set(target, event.code));
  }

  async function swapConflict() {
    if (!conflict) return;
    const pending = conflict;
    conflict = null;
    await saveWithReport(() => keymap.swap(pending.action, pending.code));
  }

  function cancelConflict() {
    conflict = null;
  }

  async function removeKey(action: ControlAction) {
    clearCapture();
    conflict = null;
    await saveWithReport(() => keymap.set(action, null));
  }

  async function resetOne(action: ControlAction) {
    clearCapture();
    conflict = null;
    const def = ACTION_META[action].defaultCode;
    const other = def ? findConflict(keymap.bindings, action, def) : null;
    if (other && def) {
      showConflict({ action, other, code: def, mode: "reset" });
      return;
    }
    await saveWithReport(() => keymap.set(action, def));
  }

  async function resetAll() {
    clearCapture();
    conflict = null;
    await saveWithReport(() => keymap.resetAll());
    app.notify("Controls reset to defaults.");
  }

  onDestroy(() => {
    clearCapture();
  });
</script>

<svelte:window onkeydowncapture={onWindowKeydown} />

<div class="controls-editor">
  <div class="top">
    <p class="hint">
      Physical keys are matched by key position (<code>W A S D</code> works across keyboard layouts).
      <kbd>Esc</kbd> is reserved to cancel or exit passthrough.
    </p>
    <button class="btn" disabled={!anyModified || saving} onclick={resetAll}>Reset all</button>
  </div>

  {#if conflict}
    <div class="conflict" role="alert" bind:this={conflictEl}>
      <div class="conflict-text">
        <strong>Key conflict:</strong>
        <kbd>{formatKeyCode(conflict.code)}</kbd> is already assigned to
        <strong>{ACTION_META[conflict.other].label}</strong>. Swap keys with {ACTION_META[conflict.other]
          .label} or cancel?
      </div>
      <div class="conflict-actions">
        <button class="btn primary" disabled={saving} onclick={swapConflict}>Swap</button>
        <button class="btn" bind:this={cancelConflictBtn} onclick={cancelConflict}>Cancel</button>
      </div>
    </div>
  {/if}

  <div class="groups">
    {#each grouped as group (group.id)}
      <div class="group">
        <div class="group-head">
          <h3>{group.title}</h3>
          {#if group.note}<span class="group-note">{group.note}</span>{/if}
        </div>
        <ul class="rows">
          {#each group.actions as meta (meta.id)}
            {@const code = keymap.bindings[meta.id]}
            {@const isCapturing = capturing === meta.id}
            {@const isDefault = code === meta.defaultCode}
            <li class="row" class:capturing={isCapturing}>
              <div class="action-info">
                <span class="action-label">{meta.label}</span>
                {#if meta.streamingOnly}
                  <span class="tag">Streaming only</span>
                {/if}
              </div>
              <div class="binding">
                {#if isCapturing}
                  <span class="capture-prompt">Press a key… (Esc to cancel)</span>
                {:else}
                  <kbd class:unbound={!code}>{formatKeyCode(code)}</kbd>
                {/if}
              </div>
              <div class="row-actions">
                <button
                  class="btn small"
                  class:primary={isCapturing}
                  disabled={saving}
                  onclick={() => (isCapturing ? clearCapture() : startCapture(meta.id))}
                >
                  {isCapturing ? "Cancel" : "Change"}
                </button>
                <button
                  class="btn small"
                  disabled={!code || saving || isCapturing}
                  onclick={() => removeKey(meta.id)}
                >
                  Remove
                </button>
                <button
                  class="btn small"
                  disabled={isDefault || saving || isCapturing}
                  onclick={() => resetOne(meta.id)}
                >
                  Reset
                </button>
              </div>
            </li>
          {/each}
        </ul>
      </div>
    {/each}
  </div>
</div>

<style>
  .controls-editor {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .top {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 16px;
    flex-wrap: wrap;
  }
  .hint {
    margin: 0;
    color: var(--muted);
    font-size: 13px;
    max-width: 620px;
  }
  .conflict {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
    padding: 12px 14px;
    border-radius: var(--radius);
    background: var(--raised);
    border-left: 4px solid var(--gold);
  }
  .conflict-text {
    font-size: 13px;
  }
  .conflict-actions {
    display: flex;
    gap: 8px;
  }
  .groups {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .group {
    padding: 12px 14px;
    border-radius: var(--radius);
    background: var(--raised);
  }
  .group-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
    margin-bottom: 8px;
  }
  h3 {
    margin: 0;
    font-size: 13px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--muted);
  }
  .group-note {
    font-size: 12px;
    color: var(--faint);
  }
  .rows {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .row {
    display: grid;
    grid-template-columns: minmax(170px, 1.3fr) minmax(130px, 1fr) auto;
    align-items: center;
    gap: 12px;
    padding: 6px 8px;
    border-radius: var(--radius);
    background: var(--surface);
  }
  .row.capturing {
    outline: 2px solid var(--green);
  }
  .action-info {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    flex-wrap: wrap;
  }
  .action-label {
    font-weight: 600;
    font-size: 13px;
  }
  .tag {
    font-size: 11px;
    color: var(--faint);
    background: var(--raised);
    padding: 1px 6px;
    border-radius: var(--radius);
  }
  .binding {
    display: flex;
    align-items: center;
  }
  .capture-prompt {
    font-size: 12px;
    color: var(--green-bright);
    font-weight: 600;
  }
  kbd {
    display: inline-block;
    padding: 2px 8px;
    border-radius: var(--radius);
    background: var(--raised);
    border: 1px solid var(--line-strong);
    font-family: inherit;
    font-size: 12px;
    font-weight: 600;
  }
  kbd.unbound {
    color: var(--faint);
    font-weight: 400;
  }
  .row-actions {
    display: flex;
    gap: 6px;
  }
  .btn.small {
    height: 28px;
    padding: 0 10px;
    font-size: 12px;
  }
  code {
    padding: 1px 5px;
    border-radius: var(--radius);
    background: var(--raised);
    font-size: 12px;
  }
</style>
