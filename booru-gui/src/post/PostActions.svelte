<script lang="ts">
  import { visible } from '../menu/layout';
  import type { Client } from '../bridge/client';
  import type { SearchPost, Job, Preferences } from '../bridge/types';
  import { labels } from '../text/downloads';
  import { t } from '../text/catalog';
  import { describe } from '../text/search';
  import { active, forPost, needsFolder, rendition, submit } from '../downloads/jobs';
  import JobStatus from '../downloads/JobStatus.svelte';
  let {
    api,
    post,
    jobs,
    preferences,
    bookmark,
  }: {
    bookmark: (post: SearchPost) => void;
    api: Client;
    post: SearchPost;
    jobs: Job[];
    preferences: Preferences | undefined;
  } = $props();
  const job = $derived(forPost(jobs, post.post));
  const actual = $derived(rendition(post, preferences?.download_quality ?? 'original'));
  const choose = $derived(needsFolder(job, !!preferences?.system_folder));
  const canStart = $derived(
    !job || (!active(job) && (!job.saved_file || job.state.status === 'succeeded')),
  );
  let busy = $state(false);
  let submitted = $state<string>();
  let error = $state('');
  let preview = $state('');
  $effect(() => {
    const key = post.selection;
    preferences?.revision;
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
      submitted = (await submit(api, post.selection, once ? 'once' : choose ? 'choose' : 'normal'))
        ?.job_id;
    } catch (e) {
      error = describe(e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="actions">
  {#if job}{#key job.job_id}<JobStatus {api} {job} compact />{/key}{/if}
  {#if canStart && !actual}<small>{t('downloads.noSource')}</small>{/if}
  <div class="buttons">
    {#each visible(preferences?.personalization?.layout ?? {}, 'post') as id}
      {#if id === 'bookmark'}<button onclick={() => bookmark(post)}>{t('bmAdd')}</button>
      {:else if canStart && actual}
        {#if id === 'save'}<button disabled={busy} onclick={() => add(true)}>
            {t('downloads.saveAs')}
          </button>
        {:else if job?.state.status !== 'succeeded'}
          <button
            class="primary"
            title={preview}
            disabled={busy || (!!submitted && !jobs.some((j) => j.job_id === submitted))}
            onclick={() => add(false)}
          >
            {choose ? t('downloads.choose') : job ? labels.again : labels.download} · {t(
              actual === 'original' ? 'downloads.original' : 'downloads.sample',
            )}
          </button>
        {/if}{/if}{/each}
  </div>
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
