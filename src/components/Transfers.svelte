<script lang="ts">
  import { archive, isActive } from "../lib/archive.svelte";
  import { formatDate, formatBytes, formatDuration } from "../lib/format";
  import { api, demoMode } from "../lib/api";
  import { app } from "../lib/state.svelte";
  import Icon from "./Icon.svelte";
  const jobs = $derived([...archive.jobs.values()]);
  const active = $derived(jobs.filter(isActive));
  const finished = $derived(jobs.filter((j) => !isActive(j)));
  const ordered = $derived([...active, ...finished.slice().reverse()]);
  const failed = $derived(finished.filter((j) => j.status === "failed").length);
  let expanded = $state(true);
  let limit = $state(5);
</script>

{#if jobs.length || archive.status.collecting}
  <section aria-label="Capture downloads">
    <div class="line">
      <button class="btn ghost" aria-expanded={expanded} onclick={() => (expanded = !expanded)}>
        <Icon name="download" size={17} /> Downloads · {archive.status.collecting
          ? "Checking history…"
          : active.length
            ? active.length + " remaining"
            : jobs.filter((j) => j.status === "saved").length + " saved"}{#if failed}
          · {failed} failed{/if}
        <Icon name="chevron" size={15} />
      </button>
      <span class="space"></span>
      {#if active.length || archive.status.collecting}<button class="btn ghost" onclick={archive.cancelAll}>
          Cancel all
        </button>{/if}
      {#if finished.length}<button class="btn ghost" onclick={archive.clearFinished}>
          Clear finished
        </button>{/if}
    </div>
    {#if expanded}
      {#each ordered.slice(0, limit) as job (job.item.id)}
        {@const path = archive.files.get(job.item.id)}
        <div class="line row">
          <Icon name={job.item.kind === "clip" ? "film" : "image"} size={19} />
          <div class="description">
            <strong>{job.item.titleName}</strong> · {formatDate(job.item.date, true)}
            <div class="muted">
              {#if job.status === "running"}
                {formatBytes(job.bytes)}{job.total ? ` / ${formatBytes(job.total)}` : ""}
                {#if job.rate > 0}
                  · {formatBytes(job.rate)}/s
                  {#if job.total && job.total > job.bytes}
                    · {formatDuration(Math.ceil((job.total - job.bytes) / job.rate))} left{/if}
                {/if}
                <progress
                  value={job.total ? job.bytes : undefined}
                  max={job.total ?? 1}
                  aria-label="Download progress"
                ></progress>
              {:else if job.status === "failed"}
                {job.error}
                {#if job.automatic}Greenroom will try again later.{/if}
              {:else if job.status === "queued" && archive.status.offline}
                Waiting for the connection…
              {:else}{job.status.charAt(0).toUpperCase() + job.status.slice(1)}{/if}
            </div>
          </div>
          {#if isActive(job)}
            <button class="btn" onclick={() => archive.cancel(job.item.id)}>Cancel</button>
          {:else if job.status !== "saved"}
            <button class="btn" onclick={() => archive.retry(job.item.id)}>Retry</button>
          {:else if path}
            <button class="btn" onclick={() => api.reveal(path).catch((e) => app.fail(e))}>
              {demoMode ? "Export sample" : "Show in folder"}
            </button>
          {/if}
        </div>
      {/each}
      {#if ordered.length > limit}<button class="btn" onclick={() => (limit += 10)}>Show more</button>{/if}
    {/if}
  </section>
{/if}

<style>
  section {
    margin: 0 var(--gutter) 16px;
    background: var(--surface);
    padding: 8px 12px;
    border-radius: var(--radius);
  }
  .line {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
  }
  .row {
    padding: 10px 12px;
    border-top: 1px solid var(--line);
    font-size: 14px;
  }
  .space,
  .description {
    flex: 1;
  }
  .muted {
    color: var(--muted);
    margin-top: 4px;
    overflow-wrap: anywhere;
  }
  progress {
    display: block;
    width: 100%;
    height: 6px;
    accent-color: var(--green);
    margin-top: 6px;
  }
</style>
