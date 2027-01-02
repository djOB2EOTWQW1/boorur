<script lang="ts">
  import Details from '../search/Details.svelte';
  import { BridgeFailure, type Client } from '../bridge/client';
  import type { Job } from '../bridge/types';
  import { availabilityReason, bridgeErrors } from '../text/bridge';
  import { t } from '../text/catalog';
  import { labels } from '../text/downloads';
  import { describe } from '../text/search';
  import { action, percent, size } from './jobs';
  let {
    api,
    job,
    blocked = false,
    compact = false,
  }: { api: Client; job: Job; blocked?: boolean; compact?: boolean } = $props();
  const statusInfo = $derived(job.state);
  const control = $derived(action(job));
  const value = $derived(percent(job));
  const openReason = $derived(availabilityReason(api.capabilities.open_saved));
  let busy = $state(false);
  let finishing = $state(false);
  let error = $state('');
  async function open() {
    error = '';
    busy = true;
    try {
      await api.openSaved(job.job_id);
    } catch (e) {
      error =
        e instanceof BridgeFailure && e.detail.code === 'unsupported_image'
          ? t('downloads.unsupportedSavedFile')
          : describe(e);
    } finally {
      busy = false;
    }
  }
  async function addToLibrary() {
    busy = true;
    error = '';
    try {
      await api.localMedia({ op: 'local_media_add_download', job_id: job.job_id });
    } catch (e) {
      error = describe(e);
    } finally {
      busy = false;
    }
  }
  async function settings() {
    try {
      await api.openSettings();
    } catch (e) {
      error = describe(e);
    }
  }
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
  {#if statusInfo.status === 'succeeded'}
    {@const quality = t(job.quality === 'original' ? 'downloads.original' : 'downloads.sample')}
    {#if openReason}
      <span class="success" title={openReason}>✓ {t('downloads.complete')} · {quality}</span>
    {:else}
      <button class="success" disabled={busy} onclick={open}>
        ✓ {t('downloads.complete')} · {quality}
      </button>
    {/if}
    {#if !compact && job.can_add_to_library}
      <button disabled={busy} onclick={addToLibrary}>{t('media.add')}</button>
    {/if}
  {:else}
    <div class="details" class:compact>
      <div class="row">
        <span class:failed={statusInfo.status === 'failed'}>
          {#if statusInfo.status === 'failed' && job.saved_file}{labels.saved}
          {:else if statusInfo.status === 'running' && job.saved_file}{labels.saving}
          {:else if statusInfo.status === 'running' && finishing}{labels.finishing}
          {:else}{labels.statuses[statusInfo.status]}{/if}
        </span>
        <small>{t(job.quality === 'original' ? 'downloads.original' : 'downloads.sample')}</small>
        {#if job.attempt > 1 && !job.saved_file}<small>{labels.attempt(job.attempt)}</small>{/if}
      </div>
      {#if statusInfo.status === 'running' && !job.saved_file}
        <progress aria-label={labels.download} max="100" {value}></progress>
        <small>
          {size(job.bytes_written)}{#if value !== undefined && job.total_bytes}
            / {size(job.total_bytes)} · {value}%{/if}
        </small>
      {:else if statusInfo.status === 'waiting_retry'}
        <small>
          {t('downloads.delay', { seconds: Math.ceil(statusInfo.retry_after_ms / 1000) })}
        </small>
      {:else if job.saved_file}
        <small>{size(job.saved_file.bytes_written)}</small>
      {/if}
    </div>
  {/if}
  {#if control}<button
      disabled={busy || blocked || (finishing && control === 'cancel')}
      onclick={run}
    >
      {labels[control]}
    </button>{/if}
  {#if statusInfo.status === 'failed'}{@const info = statusInfo.diagnostic}
    <div class="failed">
      {bridgeErrors[statusInfo.error.code]}
      {#if !compact && statusInfo.error.code === 'directory_required'}<button onclick={settings}>
          {t('settings.title')}
        </button>{/if}
      <Details
        error={statusInfo.error}
        time={info?.time ? info.time * 1000 : undefined}
        source={info?.source ?? 'file'}
        extra={' · ' + labels.attempt(job.attempt)}
      />
    </div>{/if}
  {#if job.saved_file && !compact}<div class="path">{job.saved_file.path}</div>{/if}
  {#if error}<div class="failed" role="alert">{error}</div>{/if}
</div>

<style>
  .job {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 4px 8px;
    align-items: center;
  }
  .compact,
  .success {
    background: var(--surface-active);
    padding: 0.38rem 0.55rem;
    border-radius: var(--radius-sm);
    min-height: var(--control-height);
  }
  .success {
    color: var(--accent);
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
