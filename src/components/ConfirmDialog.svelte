<script lang="ts">
  import { onMount, tick } from "svelte";
  import { fade } from "svelte/transition";
  import { app, type ConfirmRequest } from "../lib/state.svelte";

  let { request }: { request: ConfirmRequest } = $props();
  let cancelButton = $state<HTMLButtonElement>();
  // The prop reads app.confirmation, which is already null while the dialog closes.
  const answer = (ok: boolean) => request?.resolve(ok);

  onMount(() => {
    const previous = document.activeElement as HTMLElement | null;
    // Cancel is focused first so a stray Enter or A press never deletes anything.
    void tick().then(() => cancelButton?.focus());
    const unregister = app.registerBack(() => {
      answer(false);
      return true;
    });
    return () => {
      unregister();
      previous?.focus?.({ preventScroll: true });
    };
  });
</script>

<div
  class="backdrop"
  data-modal
  role="alertdialog"
  aria-modal="true"
  aria-labelledby="confirm-title"
  aria-describedby="confirm-body"
  transition:fade={{ duration: 100 }}
>
  <div class="dialog" class:danger={request.danger}>
    <h2 id="confirm-title">{request.title}</h2>
    <p id="confirm-body">{request.body}</p>
    <div class="actions">
      <button class="btn" bind:this={cancelButton} onclick={() => answer(false)}>Cancel</button>
      <button
        class="btn"
        class:danger={request.danger}
        class:primary={!request.danger}
        onclick={() => answer(true)}
      >
        {request.action}
      </button>
    </div>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 70;
    display: grid;
    place-items: center;
    padding: 24px;
    background: rgba(0, 0, 0, 0.75);
  }
  .dialog {
    width: min(460px, 100%);
    padding: 24px;
    border-radius: var(--radius);
    background: var(--surface);
    border-top: 4px solid var(--green);
  }
  .dialog.danger {
    border-top-color: var(--danger);
  }
  h2 {
    margin: 0 0 8px;
    font-size: 20px;
  }
  p {
    margin: 0 0 24px;
    color: var(--muted);
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
  .actions .btn {
    min-width: 96px;
  }
</style>
