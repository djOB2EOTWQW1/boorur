<script lang="ts">
  import type { Client } from '../bridge/client';
  import type { Job } from '../bridge/types';
  import { bridgeErrors } from '../text/bridge';
  import { labels } from '../text/downloads';
  import { describe } from '../text/search';
  import { action, percent, size } from './jobs';
  let { api, job, blocked = false }: { api: Client; job: Job; blocked?: boolean } = $props();
  const statusInfo = $derived(job.state);
  const control = $derived(action(job));
  const value = $derived(percent(job));
  let busy = $state(false);
  let finishing = $state(false);
  let error = $state('');
  async function run() {
    if (!control || busy) return;
    busy = true;
    error = '';
    finishing = false;
    try {
      if (control === 'cancel') finishing = (await api.cancel(job.job_id)).status === 'too_late';
      else await api.retry(job.job_id);
    } catch (e) {
      error = describe(e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="job">
  <div class="details">
    <div class="row">
      <span class:failed={statusInfo.status === 'failed'}>
        {#if statusInfo.status === 'failed' && job.saved_file}{labels.saved}
        {:else if statusInfo.status === 'running' && job.saved_file}{labels.saving}
        {:else if statusInfo.status === 'running' && finishing}{labels.finishing}
        {:else}{labels.statuses[statusInfo.status]}{/if}
      </span>
      {#if job.attempt > 1 && !job.saved_file}<small>{labels.attempt(job.attempt)}</small>{/if}
    </div>
    {#if statusInfo.status === 'running' && !job.saved_file}
      <progress aria-label={labels.download} max="100" {value}></progress>
      <small>
        {size(job.bytes_written)}{#if value !== undefined && job.total_bytes}
          / {size(job.total_bytes)} · {value}%{/if}
      </small>
    {:else if job.saved_file}
      <small>{size(job.saved_file.bytes_written)}</small>
    {/if}
  </div>
  {#if control}<button
      disabled={busy || blocked || (finishing && control === 'cancel')}
      onclick={run}
    >
      {labels[control]}
    </button>{/if}
  {#if statusInfo.status === 'failed'}<div class="failed">
      {bridgeErrors[statusInfo.error.code]}
    </div>{/if}
  {#if job.saved_file}<div class="path">{job.saved_file.path}</div>{/if}
  {#if error}<div class="failed" role="alert">{error}</div>{/if}
</div>

<style>
  .job {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 4px 8px;
    align-items: center;
  }
  .details {
    display: grid;
    gap: 3px;
  }
  .row {
    display: flex;
    align-items: baseline;
    gap: 6px;
    flex-wrap: wrap;
  }
  small,
  .path {
    color: var(--muted);
    font-size: var(--text-sm);
  }
  .path,
  .failed {
    grid-column: 1/-1;
    overflow-wrap: anywhere;
  }
  .failed {
    color: var(--error);
  }
  progress {
    display: block;
    width: 100%;
    height: 7px;
    accent-color: var(--accent);
  }
</style>
