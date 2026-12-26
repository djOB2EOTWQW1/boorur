<script lang="ts">
  import type { Client } from '../bridge/client';
  import type { SearchPost, Job, Quality } from '../bridge/types';
  import { labels } from '../text/downloads';
  import { t } from '../text/catalog';
  import { describe } from '../text/search';
  import { active, forPost, rendition, submit } from '../downloads/jobs';
  import JobStatus from '../downloads/JobStatus.svelte';
  let {
    api,
    post,
    jobs,
    quality,
  }: { api: Client; post: SearchPost; jobs: Job[]; quality: Quality } = $props();
  const job = $derived(forPost(jobs, post.post));
  const actual = $derived(rendition(post, quality));
  const needsFolder = $derived(
    job?.state.status === 'failed' && job.state.error.code === 'directory_required',
  );
  const canStart = $derived(
    !job || (!active(job) && (!job.saved_file || job.state.status === 'succeeded')),
  );
  let busy = $state(false);
  let submitted = $state<string>();
  let error = $state('');
  let preview = $state('');
  $effect(() => {
    const key = post.selection;
    quality;
    let current = true;
    preview = '';
    if (actual)
      void api.previewDownload(key).then(
        (p) => {
          if (current) preview = p.path;
        },
        () => {},
      );
    return () => {
      current = false;
    };
  });
  async function add(once: boolean) {
    if (busy) return;
    busy = true;
    error = '';
    try {
      submitted = (
        await submit(api, post.selection, once ? 'once' : needsFolder ? 'choose' : 'normal')
      )?.job_id;
    } catch (e) {
      error = describe(e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="actions">
  {#if job}{#key job.job_id}<JobStatus {api} {job} compact />{/key}{/if}
  {#if canStart}
    {#if actual}
      <div class="buttons">
        {#if job?.state.status !== 'succeeded'}
          <button
            class="primary"
            title={preview}
            disabled={busy || (!!submitted && !jobs.some((j) => j.job_id === submitted))}
            onclick={() => add(false)}
          >
            {needsFolder ? t('downloads.choose') : job ? labels.again : labels.download} · {t(
              actual === 'original' ? 'downloads.original' : 'downloads.sample',
            )}
          </button>
        {/if}
        <button disabled={busy} onclick={() => add(true)}>{t('downloads.saveAs')}</button>
      </div>
    {:else}<small>{t('downloads.noSource')}</small>{/if}
  {/if}
  {#if error}<span role="alert">{error}</span>{/if}
</div>

<style>
  .actions {
    display: grid;
    gap: 0.45rem;
    max-height: 24vh;
    overflow: auto;
  }
  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
  }
  .actions .primary {
    background: var(--accent);
    color: var(--canvas);
    font-weight: 600;
    flex: 1;
  }
  small {
    color: var(--muted);
  }
  [role='alert'] {
    color: var(--error);
  }
</style>
