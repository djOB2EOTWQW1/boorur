<script lang="ts">
  import { onMount } from 'svelte';
  import type { Client } from '../bridge/client';
  import type { Folder, Job } from '../bridge/types';
  import { labels } from '../text/downloads';
  import { bridgeErrors } from '../text/bridge';
  import { describe } from '../text/search';
  import { active } from './jobs';
  import JobStatus from './JobStatus.svelte';
  let {
    api,
    jobs,
    back,
    downloadFolder,
  }: {
    api: Client;
    jobs: Job[];
    back: () => void;
    downloadFolder?: string | null;
  } = $props();
  const key = (job: Job) => job.post.site + '/' + job.post.number;
  const pending = $derived(new Set(jobs.filter(active).map(key)));
  let folder = $state<Folder>();
  let busy = $state(false);
  let error = $state('');
  let returnButton: HTMLButtonElement;
  async function update(load: () => Promise<Folder>) {
    busy = true;
    error = '';
    try {
      folder = await load();
    } catch (e) {
      error = describe(e);
    } finally {
      busy = false;
    }
  }
  onMount(() => {
    returnButton.focus();
  });
  let loadedDefault: string | null | undefined;
  $effect(() => {
    if (downloadFolder !== loadedDefault || (!folder && !busy && !error)) {
      if (busy) return;
      loadedDefault = downloadFolder;
      void update(api.folder);
    }
  });
</script>

<div class="downloads">
  <div class="content">
    <header>
      <button data-back bind:this={returnButton} onclick={back}>← {labels.back}</button>
      <h2>{labels.downloads}</h2>
    </header>
    <div class="folder">
      <strong>{labels.folder}</strong>
      <div class="controls">
        <div class="path">{folder ? (folder.path ?? bridgeErrors.invalid_folder) : '…'}</div>
        <button disabled={busy} onclick={() => update(api.selectFolder)}>{labels.change}</button>
        <button disabled={busy || folder?.is_default} onclick={() => update(api.defaultFolder)}>
          {labels.reset}
        </button>
      </div>
      <small>{labels.folderHint}</small>
      {#if error}<span role="alert">{error}</span>{/if}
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
  [role='alert'] {
    color: var(--error);
  }
</style>
