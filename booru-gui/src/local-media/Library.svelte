<script lang="ts">
  import { onMount, tick } from 'svelte';
  import type { Client } from '../bridge/client';
  import type { LocalMediaEntry, MediaChoice, MediaPage } from '../bridge/types';
  import PostTags from '../post/PostTags.svelte';
  import { thumbnail } from './thumbnail';
  import Viewer from './Viewer.svelte';
  import { size } from '../downloads/jobs';
  import { t } from '../text/catalog';
  import { describe, labels, sites } from '../text/search';
  import { canOpen, MediaPages, removalTargets } from './model';

  let { api, close, permanent }: { api: Client; permanent: boolean; close: () => void } = $props();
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
  let marked = $state<string[]>([]);
  let targets = $state<LocalMediaEntry[]>([]);
  let cancelRemoval = $state<HTMLButtonElement>();
  let relinking = $state<string>();
  let viewer = $state<ReturnType<typeof Viewer>>();
  export function native(selection: string, action: string) {
    if (busy || targets.length || !viewer?.matches(selection)) return;
    if (action === 'close') {
      if (expanded) expanded = false;
      else dialog.close();
    } else if (action === 'viewer') expanded = !expanded;
    else if (action === 'fullscreen') void viewer.fullscreen();
    else if (action === 'previous' || action === 'next') void move(action === 'next' ? 1 : -1);
  }
  let expanded = $state(false);
  $effect(() => {
    if (!expanded) return;
    return () => {
      void tick().then(() => {
        const card = list?.querySelector<HTMLButtonElement>('[aria-pressed=true]');
        card?.focus({ preventScroll: true });
        card?.scrollIntoView({ block: 'nearest' });
      });
    };
  });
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
    if (
      event.defaultPrevented ||
      busy ||
      targets.length ||
      choices ||
      event.ctrlKey ||
      event.metaKey ||
      event.altKey
    )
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
      marked = [];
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

  async function manage(file?: LocalMediaEntry) {
    if (busy || loading || targets.length) return;
    error = '';
    targets = removalTargets(page.entries, marked, file);
    await tick();
    cancelRemoval?.focus();
  }

  async function dismiss() {
    targets = [];
    error = '';
    await tick();
    list?.querySelector<HTMLButtonElement>('[aria-pressed=true]')?.focus();
  }

  async function remove(deleteFiles: boolean) {
    if (!targets.length || busy) return;
    const entries = targets.map(({ id, binding }) => ({ id, binding }));
    await action(async () => {
      const result = await api.localMedia({
        op: 'local_media_remove',
        entries,
        delete_files: deleteFiles,
      });
      if (!result) return;
      targets = [];
      const failed = new Set(result.failed);
      const removed = new Set(
        entries.filter((item) => !failed.has(item.id)).map((item) => item.id),
      );
      const remaining = page.entries.filter((row) => !removed.has(row.id));
      marked = marked.filter((id) => !removed.has(id));
      const next = remaining[Math.min(index, remaining.length - 1)];
      page = { entries: remaining, more: page.more };
      if (!current) selected = next?.id;
      if (!remaining.length && page.more) await load();
      if (failed.size) {
        await load();
        error = t('media.partial', { count: failed.size, total: entries.length });
      }
      await tick();
      list?.querySelector<HTMLButtonElement>('[aria-pressed=true]')?.focus();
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
    if (targets.length) {
      event.preventDefault();
      if (!busy) void dismiss();
      return;
    }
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
  {#if targets.length}
    <section class="removal" aria-label={t('media.manage')}>
      <h3>{t('media.selected', { count: targets.length })}</h3>
      <ul>
        {#each targets as file (file.id)}
          <li><bdi>{file.path}</bdi></li>
        {/each}
      </ul>
      <button disabled={busy} onclick={() => remove(false)}>
        {t('media.remove')}<span>{t('media.keep')}</span>
      </button>
      <button
        class="danger"
        disabled={busy || targets.some((file) => !canOpen(file))}
        onclick={() => remove(true)}
      >
        {t('media.delete')}<span>
          {t(targets.some((file) => !canOpen(file)) ? 'media.notReady' : 'media.permanent')}
        </span>
      </button>
      <button bind:this={cancelRemoval} disabled={busy} onclick={dismiss}>{t('ui.cancel')}</button>
    </section>
  {:else if choices}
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
    {#if marked.length}
      <footer class="selection">
        <strong>{t('media.selected', { count: marked.length })}</strong>
        <button disabled={busy || loading} onclick={() => manage()}>{t('media.manage')}</button>
        {#if marked.length < page.entries.length}
          <button
            disabled={busy || loading}
            onclick={() => (marked = page.entries.map((row) => row.id))}
          >
            {t('media.selectLoaded')}
          </button>
        {/if}
        <button disabled={busy} onclick={() => (marked = [])}>{t('media.uncheck')}</button>
      </footer>
    {/if}
    <div class="body">
      <div class="files" bind:this={list} aria-busy={loading}>
        {#each page.entries as row (row.id)}
          <div class="tile">
            <input
              type="checkbox"
              aria-label={t('media.select', { name: row.name })}
              title={row.path}
              value={row.id}
              bind:group={marked}
              disabled={busy || loading}
            />
            <button
              class="file"
              oncontextmenu={(event) => {
                event.preventDefault();
                void manage(row);
              }}
              onkeydown={(event) => {
                if (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10')) {
                  event.preventDefault();
                  void manage(row);
                }
              }}
              aria-pressed={selected === row.id}
              onclick={() => {
                selected = row.id;
                expanded = canOpen(row);
              }}
              title={row.path}
            >
              <span class="thumbnail">
                {#if canOpen(row)}
                  <canvas aria-hidden="true" use:thumbnail={{ api, row }}></canvas>
                  <span class="fallback">{row.name.split('.').at(-1)?.toUpperCase()}</span>
                  <span class="movie">{t('search.video')}</span>
                {/if}
              </span>
              <strong>{row.name}</strong>
              <span class="caption">
                {sites[row.post.site]} #{row.post.number} · {size(row.bytes)}
              </span>
              {#if !canOpen(row)}<small>{t(`media.${row.status}`)}</small>{/if}
            </button>
          </div>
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
            {permanent}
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
              <button disabled={busy || loading} onclick={() => manage(file)}>
                {t('media.manage')}
              </button>
              <button disabled={busy} onclick={() => choose(file)}>{t('media.relink')}</button>
            </footer>
            {#if file.tags.length}
              <strong>{t('imageTags')}</strong>
              <PostTags tags={file.tags} tagClick={filter} wrap />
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
  footer {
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
  .tile {
    position: relative;
    min-width: 0;
  }
  .tile input {
    position: absolute;
    inset: 0.35rem auto auto 0.35rem;
    z-index: 1;
    width: 1.15rem;
    height: 1.15rem;
    accent-color: var(--accent);
    outline: 2px solid var(--surface);
    cursor: pointer;
  }
  .tile:has(:checked) .file {
    border-color: var(--accent);
  }
  .removal {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    margin: auto;
    width: min(100%, 34rem);
    min-height: 0;
    overflow: auto;
  }
  .removal ul {
    padding-inline-start: 1.4rem;
    margin: 0;
    max-height: 30vh;
    overflow: auto;
    user-select: text;
  }
  .removal button {
    text-align: left;
    flex-shrink: 0;
  }
  .removal button:last-child {
    align-self: flex-end;
  }
  .removal span {
    display: block;
    font-size: var(--text-sm);
    margin-top: 0.3rem;
  }
  .danger {
    color: var(--error);
  }
  .body {
    display: grid;
    grid-template-columns: minmax(0, 3fr) minmax(18rem, 2fr);
    flex: 1;
    min-height: 0;
  }
  .choices,
  .files,
  .info {
    overflow: auto;
  }
  .files {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(100%, 10rem), 1fr));
    align-content: start;
    gap: 0.4rem;
    padding: 0.4rem 0.8rem 0.4rem 0.4rem;
  }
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
  .files > p,
  .files > button {
    grid-column: 1/-1;
  }
  .file {
    display: grid;
    width: 100%;
    padding: 0;
    border-radius: 0;
    text-align: left;
    overflow: hidden;
    grid-template-columns: minmax(0, 1fr);
    gap: 0.25rem;
    padding-bottom: 0.4rem;
  }
  .thumbnail {
    aspect-ratio: 1;
    width: 100%;
    display: grid;
    place-items: center;
    position: relative;
    background: var(--canvas);
  }
  canvas {
    position: absolute;
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .fallback,
  .movie {
    display: none;
  }
  canvas:global([data-ready='false']) ~ .fallback {
    display: block;
  }
  canvas:global([data-video='true']) ~ .movie {
    position: absolute;
    bottom: 0.35rem;
    right: 0.35rem;
    display: block;
    font-size: var(--text-sm);
    color: var(--text);
    background: var(--surface);
    padding: 0.15rem 0.4rem;
  }
  .file strong,
  .file small,
  .caption {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    padding-inline: 0.45rem;
    font-size: var(--text-sm);
  }
  .file small {
    grid-area: 1/1;
    z-index: 1;
    align-self: center;
    white-space: normal;
    text-align: center;
  }
  .thumbnail {
    grid-area: 1/1;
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
  .expanded .selection,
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
