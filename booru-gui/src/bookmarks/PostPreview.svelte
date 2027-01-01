<script lang="ts">
  import type { Client } from '../bridge/client';
  import type { BookmarkPreview } from '../bridge/types';
  import { t } from '../text/catalog';
  import { describe, labels } from '../text/search';

  let {
    key,
    api,
    preview,
    error,
    close,
    manage,
  }: {
    key: string;
    api: Client;
    preview: BookmarkPreview | null | undefined;
    error: string;
    close: () => void;
    manage: (trigger: HTMLButtonElement) => void;
  } = $props();

  let panel = $state<HTMLElement>();
  let failed = $state.raw(new Set<string>());
  let art = $state<{ image: string | null; download: boolean; viewer: boolean }>();
  let loading = $state(false);
  let queued = $state(false);
  let submitting = $state(false);
  const local = $derived(preview?.image ?? null);
  const displayedArt = $derived(art?.image && !failed.has(art.image) ? art.image : local);

  let enlarged = $state(false);
  let actionError = $state('');

  async function act(run: () => Promise<unknown>) {
    actionError = '';
    try {
      await run();
    } catch (error) {
      actionError = describe(error);
    }
  }

  async function load(selection: string) {
    loading = true;
    await act(async () => {
      art = await api.bookmarks({ op: 'bookmark_art', selection });
    });
    loading = false;
  }

  async function download(selection: string) {
    submitting = true;
    await act(async () => {
      await api.enqueue(selection);
      queued = true;
    });
    submitting = false;
  }

  function viewer(selection: string) {
    void act(() =>
      api.viewer(
        selection,
        false,
        [{ group: 0, parent: '', label: t('closePanel'), action: 'close', enabled: true }],
        0,
      ),
    );
  }

  function revoke(image: HTMLImageElement) {
    return { destroy: () => image.removeAttribute('src') };
  }
</script>

<svelte:document
  onkeydowncapture={(event) => {
    if (
      event.key === 'Escape' &&
      panel?.contains(document.activeElement) &&
      !document.querySelector('dialog[open]')
    ) {
      event.stopPropagation();
      close();
    }
  }}
/>

<aside aria-label={t('bmInspect')} bind:this={panel}>
  <header>
    <h2>{key.replace(':', ' · #')}</h2>
    <button onclick={(event) => manage(event.currentTarget)}>{t('bmPostActions')}</button>
    <button onclick={close}>{t('closePanel')}</button>
  </header>
  {#if error}
    <p role="alert">{error}</p>
  {:else if preview === undefined}
    <p role="status">{t('settings.loading')}</p>
  {:else if preview}
    {@const uri = displayedArt}
    <div class="art" class:enlarged>
      {#if uri && !failed.has(uri)}
        {#key uri}
          <img alt={key} src={uri} use:revoke onerror={() => (failed = new Set(failed).add(uri))} />
        {/key}
      {:else}
        <p>{t('bmNoPreview')}</p>
      {/if}
    </div>
    <div class="actions">
      {#if !art}
        <button disabled={loading} onclick={() => load(preview!.selection)}>
          {t(loading ? 'settings.loading' : 'bmLoadArt')}
        </button>
      {/if}
      {#if art?.viewer && api.capabilities.viewer === 'available'}
        <button onclick={() => viewer(preview!.selection)}>{t('openViewer')}</button>
      {/if}
      {#if art?.download}
        <button disabled={submitting || queued} onclick={() => download(preview!.selection)}>
          {t(queued ? 'bmQueued' : 'downloads.download')}
        </button>
      {/if}
      {#if uri && !failed.has(uri)}
        <button aria-pressed={enlarged} onclick={() => (enlarged = !enlarged)}>
          {t(enlarged ? 'bmFitImage' : 'bmEnlargeImage')}
        </button>
      {/if}
      {#if api.capabilities.open_link === 'available'}
        <button onclick={() => act(() => api.openPost(preview!.selection))}>
          {t('downloads.browser')}
        </button>
      {/if}
      {#if api.capabilities.copy_post === 'available'}
        <button onclick={() => act(() => api.copyPost(preview!.selection, 'page'))}>
          {t('bmCopyLink')}
        </button>
        <button onclick={() => act(() => api.copyPost(preview!.selection, 'id'))}>
          {t('bmCopyId')}
        </button>
        {#if preview.tags.length}
          <button onclick={() => act(() => api.copyPost(preview!.selection, 'tags'))}>
            {t('bmCopyTags')}
          </button>
        {/if}
      {/if}
    </div>
    {#if actionError}<p role="alert">{actionError}</p>{/if}
    <div class="details">
      <strong>{labels[preview.rating]}</strong>
      <ul>
        {#each preview.tags as tag}<li>{tag}</li>{/each}
      </ul>
    </div>
  {/if}
</aside>

<style>
  aside {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    min-height: 0;
    min-width: 0;
    overflow: auto;
    border-left: 1px solid var(--border);
    padding: var(--space-2);
    background: var(--surface);
  }
  header,
  .actions,
  ul {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1);
  }
  h2 {
    flex-basis: 100%;
    margin: 0;
    font-size: 1rem;
    overflow-wrap: anywhere;
  }
  .art {
    display: grid;
    place-items: center;
    min-height: 9rem;
    height: min(36vh, 30rem);
    flex-shrink: 0;
    background: var(--canvas);
    overflow: auto;
  }
  img {
    width: 100%;
    height: 100%;
    min-width: 0;
    min-height: 0;
    object-fit: contain;
  }
  .art.enlarged {
    display: block;
  }
  .enlarged img {
    width: 200%;
    height: auto;
  }
  .details {
    overflow-wrap: anywhere;
  }
  ul {
    list-style: none;
    padding: 0;
    margin: var(--space-2) 0;
  }
  li {
    padding: 0 var(--space-1);
    color: var(--muted);
  }
</style>
