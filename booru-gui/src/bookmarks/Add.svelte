<script lang="ts">
  import { onMount, tick } from 'svelte';
  import type { Client } from '../bridge/client';
  import type { SearchPost, BookmarkDraft } from '../bridge/types';
  import { t } from '../text/catalog';
  import { describe } from '../text/search';
  import { flatTree, initialFolders, changeFolder } from './library';
  let {
    api,
    post,
    create,
    initial,
    close,
  }: {
    api: Client;
    post: SearchPost;
    create: boolean;
    initial: BookmarkDraft;
    close: (message?: string) => void;
  } = $props();
  let dialog: HTMLDialogElement;
  let draft = $state.raw<BookmarkDraft>();
  let selected = $state<string[]>([]);
  let names = $state<string[]>([]);
  let query = $state(''),
    name = $state(''),
    error = $state('');
  let creating = $state(false),
    busy = $state(false),
    broken = $state(false);
  let field = $state<HTMLInputElement>();
  function bind(img: HTMLImageElement) {
    return { destroy: api.bindPreview(img, post.selection) };
  }
  function newFolder() {
    if (!name.trim()) return;
    names.push(name.trim());
    name = '';
    creating = false;
  }
  async function load() {
    error = '';
    try {
      const result = await api.bookmarks({ op: 'bookmark_prepare', selection: post.selection });
      draft = result;
      selected = initialFolders(result);
    } catch (e) {
      error = describe(e);
    }
  }
  onMount(() => {
    creating = create;
    dialog.showModal();
    draft = initial;
    selected = initialFolders(initial);
    return () => dialog.close();
  });
  async function save() {
    if (busy || !draft) return;
    busy = true;
    error = '';
    try {
      const saved = await api.bookmarks({
        op: 'bookmark_save',
        selection: post.selection,
        revision: draft.revision,
        folders: [...selected],
        drafts: [...names],
      });
      close(saved.download_failed ? t('bmFailed') : '');
    } catch (e) {
      error = describe(e);
      draft = undefined;
    } finally {
      busy = false;
    }
  }
</script>

<dialog
  bind:this={dialog}
  aria-label={t('bmAdd')}
  oncancel={(e) => {
    e.preventDefault();
    if (!busy) close();
  }}
>
  <h2>{t('bmAdd')}</h2>
  <div class="body">
    <aside>
      {#if post.has_preview && !broken}<img
          use:bind
          alt={post.post.number}
          onerror={() => (broken = true)}
        />{:else}{t('bmNoPreview')}{/if}
      <strong>{post.post.site} · #{post.post.number}</strong>
    </aside>
    <section>
      <input type="search" placeholder={t('bmFind')} aria-label={t('bmFind')} bind:value={query} />
      {#if draft}
        <div class="choices">
          {#each flatTree(draft.folders, query) as f (f.id)}
            <label style:padding-left={Math.min(f.depth, 6) + 'rem'} title={f.path}>
              <input
                type="checkbox"
                value={f.id}
                checked={selected.includes(f.id)}
                onchange={(e) => (selected = changeFolder(selected, f.id, e.currentTarget.checked))}
                disabled={busy}
              />
              <span>
                {f.name}
                {#if draft.members.includes(f.id)}<small>{t('bmExisting')}</small>{/if}
                {#if draft.suggested.includes(f.id)}<small>
                    {t('bmMatch')} · {draft.rules
                      .filter(
                        (r) =>
                          r.id === f.id &&
                          (!r.site || r.site === post.post.site) &&
                          post.tags.some((tag) => tag.name === r.tag),
                      )
                      .map((r) => r.tag)
                      .join(', ')}
                  </small>{/if}
              </span>
            </label>
          {/each}
          {#each names as n, i}<label>
              <input
                type="checkbox"
                checked
                disabled={busy}
                onchange={() => names.splice(i, 1)}
              />{n}
            </label>{/each}
        </div>
        <small>
          {selected.length + names.length
            ? t('bmCount', { count: selected.length + names.length })
            : t('bmUnsortedHint')}
        </small>
        {#if creating}<form
            onsubmit={(e) => {
              e.preventDefault();
              newFolder();
            }}
          >
            <input
              bind:this={field}
              aria-label={t('bmName')}
              placeholder={t('bmName')}
              bind:value={name}
            /><button disabled={!name.trim()}>{t('bmCreate')}</button>
          </form>{/if}
      {:else if !error}{t('settings.loading')}{/if}
      {#if error}<span role="alert">
          {error}<button onclick={load}>{t('settings.retry')}</button>
        </span>{/if}
    </section>
  </div>
  <footer>
    <button
      disabled={busy || !draft}
      onclick={async () => {
        creating = true;
        await tick();
        field?.focus();
      }}
    >
      {t('bmNew')}
    </button>
    <button disabled={busy} onclick={() => close()}>{t('ruleCancel')}</button>
    <button class="primary" disabled={busy || !draft || !!name.trim()} onclick={save}>
      {t('bmSave')}
    </button>
  </footer>
</dialog>

<style>
  dialog {
    width: min(44rem, 94vw);
    background: var(--surface);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    padding: 1.2rem;
  }
  dialog::backdrop {
    background: #0009;
  }
  h2 {
    font-size: 1.12rem;
    margin: 0 0 1rem;
  }
  .body {
    display: grid;
    grid-template-columns: 34% minmax(0, 1fr);
    gap: 1.25rem;
  }
  section,
  aside {
    display: flex;
    flex-direction: column;
    gap: 0.65rem;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  img {
    width: 100%;
    height: min(32vh, 16rem);
    object-fit: contain;
    background: var(--canvas);
  }
  .choices {
    overflow: auto;
    min-height: 6rem;
    max-height: 34vh;
    flex: 1;
  }
  label,
  form,
  footer {
    display: flex;
    gap: 0.6rem;
    align-items: center;
  }
  label {
    min-height: 2.1rem;
    cursor: pointer;
  }
  label:hover {
    background: var(--surface-active);
  }
  small {
    display: block;
    color: var(--accent);
  }
  input {
    min-width: 0;
    accent-color: var(--accent);
  }
  input:not([type='checkbox']) {
    background: var(--canvas);
    padding: 0.5rem;
    border: 1px solid var(--border);
    color: inherit;
    flex: auto;
  }
  footer {
    margin-top: 1rem;
  }
  footer button:first-child {
    margin-right: auto;
  }
  .primary {
    background: var(--accent);
    color: var(--canvas);
  }
  [role='alert'] {
    color: var(--error);
  }
</style>
