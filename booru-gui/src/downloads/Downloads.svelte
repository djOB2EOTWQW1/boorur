<script lang="ts">
  import { onMount } from 'svelte';
  import type { Client } from '../bridge/client';
  import type { Job } from '../bridge/types';
  import { t } from '../text/catalog';
  import { labels } from '../text/downloads';
  import { bridgeErrors } from '../text/bridge';

  import { active } from './jobs';
  import JobStatus from './JobStatus.svelte';
  let {
    api,
    jobs,
    back,
    showMedia,
    downloadFolder,
  }: {
    api: Client;
    jobs: Job[];
    back: () => void;
    showMedia: () => void;
    downloadFolder?: string | null;
  } = $props();
  const key = (job: Job) => job.post.site + '/' + job.post.number;
  const pending = $derived(new Set(jobs.filter(active).map(key)));
  let returnButton: HTMLButtonElement;
  onMount(() => {
    returnButton.focus();
  });
</script>

<div class="downloads">
  <div class="content">
    <header>
      <button data-back bind:this={returnButton} onclick={back}>← {labels.back}</button>
      <h2>{labels.downloads}</h2>
      <button onclick={showMedia}>{t('media.title')}</button>
    </header>
    <div class="folder">
      <strong>{labels.folder}</strong>
      <div class="controls">
        <div class="path">{downloadFolder ?? bridgeErrors.directory_required}</div>
      </div>
      <small>{labels.folderHint}</small>
    </div>
    <div class="summary">
      {labels.count(
        jobs.filter(active).length,
        jobs.filter((j) => j.state.status === 'failed').length,
      )}
    </div>
    <ul>
      {#each jobs as job (job.job_id)}
        <li>
          <strong>{labels.title(job.post)}</strong>
          <JobStatus {api} {job} blocked={!active(job) && pending.has(key(job))} />
        </li>
      {:else}
        <li class="empty">{labels.empty}</li>
      {/each}
    </ul>
  </div>
</div>

<style>
  .downloads {
    position: fixed;
    inset: 0;
    background: var(--canvas);
    padding: 24px;
    overflow: auto;
    z-index: 3;
  }
  .content {
    max-width: 900px;
    margin: 0 auto;
  }
  header,
  .controls {
    display: flex;
    gap: 12px;
    align-items: center;
  }
  header {
    gap: 20px;
    margin-bottom: 24px;
  }
  h2 {
    margin: 0;
    font-size: var(--text-title);
  }
  .folder {
    display: grid;
    gap: 8px;
    background: var(--surface);
    border-radius: 8px;
    padding: 16px;
  }
  .path {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
    user-select: text;
  }
  small,
  .summary {
    color: var(--muted);
  }
  .summary {
    padding: 24px 0 12px;
  }
  ul {
    list-style: none;
    padding: 0;
    margin: 0;
  }
  li.empty {
    display: block;
    color: var(--muted);
  }
  li {
    border-top: 1px solid var(--border);
    padding: 16px 0;
    display: grid;
    grid-template-columns: minmax(160px, 25%) 1fr;
    gap: 16px;
    overflow-wrap: anywhere;
  }
</style>
