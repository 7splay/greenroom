<script lang="ts">
  import { slide } from "svelte/transition";
  import { archive, isActive } from "../lib/archive.svelte";
  import { formatDate, formatBytes, formatDuration } from "../lib/format";
  import Icon from "./Icon.svelte";
  const jobs = $derived([...archive.jobs.values()]);
  const active = $derived(jobs.filter(isActive));
  const failed = $derived(jobs.filter((j) => !isActive(j)));
  const ordered = $derived([...active, ...failed.slice().reverse()]);
  /** What is left to do or to look at. Without any of it, there is nothing to show. */
  const summary = $derived(
    [
      archive.status.collecting ? "Checking history…" : active.length && `${active.length} remaining`,
      failed.length && `${failed.length} failed`,
    ]
      .filter(Boolean)
      .join(" · "),
  );
  let expanded = $state(true);
  let limit = $state(5);
</script>

{#if summary}
  <!-- It would only flash up for a small download, so it waits a little. -->
  <section
    aria-label="Capture downloads"
    in:slide={{ delay: 600, duration: 160 }}
    out:slide={{ duration: 160 }}
  >
    <div class="line">
      <button class="btn ghost" aria-expanded={expanded} onclick={() => (expanded = !expanded)}>
        <Icon name="download" size={17} /> Downloads · {summary}
        <Icon name="chevron" size={15} />
      </button>
      <span class="space"></span>
      {#if active.length || archive.status.collecting}<button class="btn ghost" onclick={archive.cancelAll}>
          Cancel all
        </button>{/if}
      {#if failed.length}<button class="btn ghost" onclick={archive.dismissFailed}>
          Dismiss failed
        </button>{/if}
    </div>
    {#if expanded}
      {#each ordered.slice(0, limit) as job (job.item.id)}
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
              {:else}
                {archive.status.offline ? "Waiting for the connection…" : "Queued"}
              {/if}
            </div>
          </div>
          {#if isActive(job)}
            <button class="btn" onclick={() => archive.cancel(job.item.id)}>Cancel</button>
          {:else}
            <button class="btn" onclick={() => archive.retry(job.item.id)}>Retry</button>
          {/if}
        </div>
      {/each}
      {#if ordered.length > limit}<button class="btn" onclick={() => (limit += 10)}>Show more</button>{/if}
    {/if}
  </section>
{/if}

<style>
  section {
    /* Or the page squeezes it while it opens and closes. */
    flex: none;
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
