<script lang="ts">
  import type { Client } from '../bridge/client';
  import type { SearchPost, Job } from '../bridge/types';
  import { labels } from '../text/downloads';
  import { bridgeErrors } from '../text/bridge';
  import { describe } from '../text/search';
  import { active, forPost } from '../downloads/jobs';
  import JobStatus from '../downloads/JobStatus.svelte';
  let { api, post, jobs }: { api: Client; post: SearchPost; jobs: Job[] } = $props();
  const job = $derived(forPost(jobs, post.post));
  let busy = $state(false);
  let submitted = $state<string>();
  let error = $state('');
  async function add() {
    if (busy) return;
    busy = true;
    error = '';
    try {
      submitted = (await api.enqueue(post.selection)).job_id;
    } catch (e) {
      error = describe(e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="actions">
  {#if !post.has_original}
    <small>{bridgeErrors.missing_original_url}</small>
  {:else if !job || job.state.status === 'succeeded' || (!active(job) && !job.saved_file)}
    <button
      class="primary"
      disabled={busy || (!!submitted && !jobs.some((j) => j.job_id === submitted))}
      onclick={add}
    >
      <svg
        width="16"
        height="16"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        aria-hidden="true"
      >
        <path d="M12 3v12m-5-5 5 5 5-5M4 16v5h16v-5" />
      </svg>
      {job?.state.status === 'succeeded' ? labels.again : labels.download}
    </button>
  {/if}
  {#if job}{#key job.job_id}<JobStatus {api} {job} />{/key}{/if}
  {#if error}<span role="alert">{error}</span>{/if}
</div>

<style>
  .actions {
    display: grid;
    gap: 8px;
    max-height: 23vh;
    overflow: auto;
  }
  .actions .primary {
    display: flex;
    gap: 8px;
    align-items: center;
    justify-content: center;
    background: var(--accent);
    color: var(--canvas);
    font-weight: 600;
  }
  [role='alert'] {
    color: var(--error);
  }
  small {
    color: var(--muted);
  }
</style>
