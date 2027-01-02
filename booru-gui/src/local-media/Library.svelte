<script lang="ts">
  import { onMount, tick } from 'svelte';
  import type { Client } from '../bridge/client';
  import type { LocalMediaEntry, MediaChoice, MediaPage } from '../bridge/types';
  import Viewer from './Viewer.svelte';
  import { size } from '../downloads/jobs';
  import { t } from '../text/catalog';
  import { describe, labels, sites } from '../text/search';
  import { canOpen, MediaPages } from './model';

  let { api, close }: { api: Client; close: () => void } = $props();
  let dialog: HTMLDialogElement;
  let search = $state<HTMLInputElement>();
  let list = $state<HTMLDivElement>();
  const pages = new MediaPages();
  let page = $state<MediaPage>({ entries: [], more: false });
  let query = $state('');
  let selected = $state<string>();
  let current = $derived(page.entries.find((row) => row.id === selected));
  let loading = $state(false);
  let busy = $state(false);
  let error = $state('');
  let choices = $state<MediaChoice[]>();
  let checked = $state<string[]>([]);
  let relinking = $state<string>();
  let viewer = $state<ReturnType<typeof Viewer>>();
  export function native(selection: string, action: string) {
    if (!viewer?.matches(selection)) return;
    if (action === 'close') {
      if (expanded) expanded = false;
      else dialog.close();
    } else if (action === 'viewer') expanded = !expanded;
    else if (action === 'fullscreen') void viewer.fullscreen();
    else if (action === 'previous' || action === 'next') void move(action === 'next' ? 1 : -1);
  }
  let expanded = $state(false);
  let index = $derived(page.entries.findIndex((row) => row.id === selected));

  async function move(delta: number) {
    const target = index + delta;
    if (target === page.entries.length && page.more && !loading) await load(true);
    const file = page.entries[target];
    if (!file) return;
    selected = file.id;
    await tick();
    const row = list?.querySelector<HTMLButtonElement>('[aria-pressed=true]');
    row?.scrollIntoView({ block: 'nearest' });
    if (!expanded && document.activeElement?.classList.contains('file')) row?.focus();
  }

  function navigate(event: KeyboardEvent) {
    if (event.defaultPrevented || busy || choices || event.ctrlKey || event.metaKey || event.altKey)
      return;
    if (event.target instanceof HTMLInputElement) {
      if (event.target === search && event.key === 'ArrowDown') {
        event.preventDefault();
        list?.querySelector<HTMLButtonElement>('[aria-pressed=true]')?.focus();
      }
      return;
    }
    if (['ArrowLeft', 'ArrowUp', 'ArrowDown', 'ArrowRight'].includes(event.key)) {
      event.preventDefault();
      void move(['ArrowLeft', 'ArrowUp'].includes(event.key) ? -1 : 1);
    } else if (
      event.key === 'Enter' &&
      event.target instanceof Element &&
      event.target.classList.contains('file')
    ) {
      event.preventDefault();
      expanded = true;
    }
  }

  function filter(text: string) {
    query = text;
    search?.focus();
    void load();
  }

  onMount(() => {
    dialog.showModal();
    search?.focus();
    void load();
  });

  async function load(append = false) {
    const previous = append ? page.entries : [];
    const before = previous.at(-1)?.id;
    if (!append) {
      page = { entries: [], more: false };
      if (list) list.scrollTop = 0;
    }
    loading = true;
    error = '';
    try {
      const next = await pages.fetch(
        () => api.localMedia({ op: 'local_media_list', query, before }),
        previous,
      );
      if (!next) return;
      page = next;
      if (!current) selected = next.entries[0]?.id;
    } catch (e) {
      error = describe(e);
    }
    loading = false;
  }

  async function action(run: () => Promise<void>) {
    error = '';
    busy = true;
    try {
      await run();
    } catch (e) {
      error = describe(e);
    } finally {
      busy = false;
    }
  }

  async function choose(entry?: LocalMediaEntry) {
    await action(async () => {
      const result = entry
        ? await api.localMedia({ op: 'local_media_relink', id: entry.id })
        : await api.localMedia({ op: 'local_media_scan' });
      if (result) {
        relinking = entry?.id;
        choices = result.candidates;
        checked = choices.map((item) => item.key);
      }
    });
  }

  function cancel() {
    const key = choices?.[0]?.key;
    if (key) void api.localMedia({ op: 'local_media_discard', key }).catch(() => {});
    clearChoices();
  }

  function clearChoices() {
    choices = undefined;
    checked = [];
    relinking = undefined;
    error = '';
  }

  async function confirm() {
    await action(async () => {
      const id = relinking;
      const keys = checked;
      clearChoices();
      if (id) await api.localMedia({ op: 'local_media_relink', id, key: keys[0] });
      else {
        await api.localMedia({ op: 'local_media_import', keys });
        query = '';
        selected = undefined;
      }
      await load();
    });
  }

  async function open(entry: LocalMediaEntry) {
    await action(async () => {
      try {
        await api.localMedia({ op: 'local_media_open', id: entry.id });
      } catch (e) {
        await load();
        throw e;
      }
    });
  }
</script>

<dialog
  bind:this={dialog}
  class:expanded
  onkeydown={navigate}
  class="media-library"
  aria-labelledby="media-title"
  onclose={() => {
    cancel();
    close();
  }}
  oncancel={(event) => {
    if (expanded) {
      event.preventDefault();
      expanded = false;
      return;
    }
    if (busy || choices) {
      event.preventDefault();
      if (!busy) cancel();
    }
  }}
>
  <header>
    <h2 id="media-title">{t('media.title')}</h2>
    <button disabled={busy} onclick={() => dialog.close()}>{t('ruleClose')}</button>
  </header>
  {#if error}<div role="alert">{error}</div>{/if}
  {#if choices}
    {#if !relinking && choices.length}
      <footer>
        <button
          onclick={() =>
            (checked = checked.length === choices?.length ? [] : choices!.map((item) => item.key))}
        >
          {t(checked.length === choices.length ? 'media.uncheck' : 'media.all')}
        </button>
        <span>{checked.length} / {choices.length}</span>
      </footer>
    {/if}
    <h3>{t(relinking ? 'media.confirm' : 'media.choose')}</h3>
    <div class="choices">
      {#each choices as item (item.key)}
        <label>
          {#if !relinking}<input type="checkbox" value={item.key} bind:group={checked} />{/if}
          <strong>{sites[item.post.site]} #{item.post.number}</strong>
          <span>{item.path}</span>
        </label>
      {:else}<p>{t('media.noCandidates')}</p>{/each}
    </div>
    <footer>
      <button onclick={cancel}>{t('ui.cancel')}</button>
      <button class="primary" disabled={!checked.length || busy} onclick={confirm}>
        {t(relinking ? 'media.confirm' : 'media.add')}
      </button>
    </footer>
  {:else}
    <div class="tools">
      <input
        type="search"
        bind:this={search}
        value={query}
        disabled={busy}
        aria-label={t('media.search')}
        placeholder={t('media.search')}
        oninput={(event) => {
          query = event.currentTarget.value;
          void load();
        }}
      />
      {#if query}<button disabled={busy} onclick={() => filter('')}>{t('media.clear')}</button>{/if}
      <button disabled={busy || loading} onclick={() => load()}>{t('storageText.refresh')}</button>
      <button disabled={busy || loading} onclick={() => choose()}>{t('media.scan')}</button>
    </div>
    <div class="body">
      <div class="files" bind:this={list} aria-busy={loading}>
        {#each page.entries as row (row.id)}
          <button
            class="file"
            aria-pressed={selected === row.id}
            onclick={() => (selected = row.id)}
            ondblclick={() => {
              selected = row.id;
              expanded = true;
            }}
            title={row.path}
          >
            <strong>{row.name}</strong>
            <span class="format">{row.name.split('.').at(-1)?.toUpperCase()}</span>
            <span>{sites[row.post.site]} #{row.post.number} · {size(row.bytes)}</span>
            {#if !canOpen(row)}<small>{t(`media.${row.status}`)}</small>{/if}
          </button>
        {:else}
          {#if !loading && !error}<p>{t(query ? 'media.none' : 'media.empty')}</p>{/if}
        {/each}
        {#if loading}<p role="status">{t('search.loading')}</p>
        {:else if page.more}<button disabled={busy} onclick={() => load(true)}>
            {t('search.more')}
          </button>{/if}
      </div>
      {#if current}
        {@const file = current}
        <aside>
          <Viewer
            bind:this={viewer}
            {api}
            {file}
            {index}
            count={page.entries.length}
            more={page.more}
            {move}
            bind:expanded
          />
          <section class="info">
            <h3>{file.name}</h3>
            <div>{sites[file.post.site]} #{file.post.number} · {labels[file.rating]}</div>
            <span>{file.path}</span>
            {#if file.status !== 'ready'}<div role="status">{t(`media.${file.status}`)}</div>{/if}
            <footer>
              <button
                class="primary"
                disabled={busy || !canOpen(file) || api.capabilities.open_saved !== 'available'}
                onclick={() => open(file)}
              >
                {t('media.system')}
              </button>
              <button disabled={busy} onclick={() => choose(file)}>{t('media.relink')}</button>
            </footer>
            {#if file.tags.length}
              <strong>{t('imageTags')}</strong>
              <div class="tags">
                {#each file.tags as tag}<button
                    title={t('media.filter')}
                    onclick={() => filter(tag)}
                  >
                    {tag}
                  </button>{/each}
              </div>
            {/if}
          </section>
        </aside>
      {/if}
    </div>
  {/if}
</dialog>

<style>
  dialog[open] {
    display: flex;
    flex-direction: column;
    gap: 1rem;
    width: min(80rem, 96vw);
    height: min(56rem, 94vh);
    padding: 1.25rem;
    background: var(--canvas);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    overflow-wrap: anywhere;
  }
  dialog::backdrop {
    background: #0009;
  }
  header,
  .tools,
  footer,
  .tags {
    display: flex;
    gap: 0.6rem;
    align-items: center;
    flex-wrap: wrap;
  }
  header {
    justify-content: space-between;
  }
  h2,
  h3,
  p {
    margin: 0;
  }
  h2 {
    font-size: var(--text-title);
  }
  input[type='search'] {
    flex: 1;
    min-width: 12rem;
  }
  input[type='search'],
  button {
    background: var(--surface);
    color: inherit;
    font: inherit;
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    padding: 0.5rem 0.75rem;
    min-height: var(--control-height);
  }
  button {
    cursor: pointer;
  }
  button:hover:enabled,
  button[aria-pressed='true'] {
    background: var(--surface-active);
  }
  .primary,
  button[aria-pressed='true'] {
    border-color: var(--accent);
    color: var(--accent);
  }
  button:disabled {
    opacity: 0.55;
    cursor: default;
  }
  .body {
    display: grid;
    grid-template-columns: minmax(15rem, 34%) minmax(0, 1fr);
    flex: 1;
    min-height: 0;
  }
  .choices,
  .files,
  .info {
    overflow: auto;
  }
  .files {
    padding: 0.4rem 0.8rem 0.4rem 0.4rem;
  }
  .file,
  label {
    display: grid;
    gap: 0.3rem;
    width: 100%;
    text-align: left;
    padding: 0.8rem;
    margin-bottom: 0.3rem;
  }
  label {
    grid-template-columns: auto 1fr;
    background: var(--surface);
    align-items: center;
  }
  label span {
    grid-column: 1/-1;
  }
  aside {
    display: grid;
    grid-template-rows: minmax(13rem, 1fr) minmax(0, auto);
    min-height: 0;
    padding-left: 1rem;
    border-left: 1px solid var(--border);
  }
  .info {
    display: grid;
    gap: 0.6rem;
    padding: 0.75rem 0.4rem;
    max-height: 15rem;
    user-select: text;
  }
  .file {
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: center;
  }
  .file span:not(.format),
  .file small {
    grid-column: 1/-1;
  }
  .format {
    font-size: var(--text-sm);
    letter-spacing: 0.03em;
  }
  .tags button {
    color: var(--tag-general);
    min-height: 0;
    padding: 0.22rem 0.48rem;
    border-radius: var(--radius-sm);
  }
  .expanded[open] {
    max-width: none;
    max-height: none;
    width: 100vw;
    height: 100dvh;
    border: 0;
    border-radius: 0;
    padding: 0.65rem;
  }
  .expanded header,
  .expanded .tools,
  .expanded .files,
  .expanded .info {
    display: none;
  }
  .expanded .body,
  .expanded aside {
    display: flex;
    flex: 1;
    min-width: 0;
    border: 0;
    padding: 0;
  }
  span,
  p {
    color: var(--muted);
  }
  small,
  [role='alert'] {
    color: var(--error);
  }
  .tags {
    gap: 0.4rem 0.8rem;
  }
  @media (max-width: 42rem) {
    .body {
      grid-template-columns: 1fr;
      grid-template-rows: minmax(5rem, 28%) minmax(0, 1fr);
    }
    aside {
      padding: 0;
      grid-template-rows: minmax(10rem, 1fr) minmax(0, auto);
      border-left: 0;
      border-top: 1px solid var(--border);
    }
  }
</style>
