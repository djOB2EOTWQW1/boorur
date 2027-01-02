<script lang="ts">
  import PostTags from '../post/PostTags.svelte';
  import { onMount, tick, untrack } from 'svelte';
  import type { Client } from '../bridge/client';
  import type {
    LibraryPage,
    BookmarkEdit,
    BookmarkPreview,
    Site,
    LocalPost,
  } from '../bridge/types';
  import { t } from '../text/catalog';
  import { describe, sites } from '../text/search';
  import { flatTree, transfer, windowRows, restorePages, bookmarkFocus } from './library';
  import PostPreview from './PostPreview.svelte';
  let {
    api,
    query,
    revision,
    rules,
  }: { api: Client; query: string; revision: string; rules: boolean } = $props();
  let page = $state.raw<LibraryPage>();
  let view = $state('unsorted'),
    recent = $state(true),
    error = $state(''),
    busy = $state(false);
  let refresh = $state(0),
    mode = $state(''),
    name = $state(''),
    parent = $state(''),
    tag = $state(''),
    site = $state<Site | ''>(''),
    chosen = $state(''),
    target = $state('');
  let selecting = $state(false);
  let selected = $state.raw(new Set<string>());
  let confirmation = $state.raw<{
    revision: string;
    view: string;
    query: string;
    keys: string[];
    from_folder: boolean;
    folderName: string;
  }>();
  let cancelButton = $state<HTMLButtonElement>();
  let selectionButton = $state<HTMLButtonElement>();
  let selectionScope = '';
  const focus = bookmarkFocus<BookmarkPreview | null>();
  let inspected = $state('');
  let preview = $state.raw<BookmarkPreview | null>();
  let previewError = $state('');
  let menuTrigger: HTMLElement | undefined;
  let scroll = $state<HTMLDivElement>(),
    dialog: HTMLDialogElement;
  let width = $state(0),
    height = $state(0),
    top = $state(0);
  let images = $state.raw(new Map<string, string | null>());
  let drag: { kind: 'folder' | 'post'; id: string } | undefined;
  let showRules = false;
  onMount(() => {
    showRules = rules;
  });
  const tree = $derived(flatTree(page?.folders ?? []));
  const current = $derived(tree.find((f) => f.id === view));
  const siblings = $derived(tree.filter((f) => f.parent === current?.parent));
  const index = $derived(siblings.findIndex((f) => f.id === view));
  const manual = $derived(!recent && !query.trim());
  type Item = { key: string; label: string; folder?: string; post?: LocalPost };
  const covers = $derived(
    tree
      .filter((f) => !query.trim() && f.parent === (view === 'unsorted' ? null : view))
      .map((f) => ({ key: 'cover:' + f.id, label: f.name + ' · ' + f.count, folder: f.id })),
  );
  const items = $derived<Item[]>([
    ...covers,
    ...(page?.posts ?? []).map((post) => ({
      key: post.key,
      post,
      label: post.key.replace(':', ' · #'),
    })),
  ]);
  const range = $derived(windowRows(items.length, top, width, height));
  const visible = $derived(items.slice(range.start, range.end));
  const active = $derived(page?.posts.find((p) => p.key === chosen));
  const position = $derived(page?.posts.findIndex((p) => p.key === chosen) ?? -1);
  let restore:
    { view: string; top: number; left: number; count: number; focus?: string } | undefined;
  let sidebar = $state<HTMLElement>();
  function rememberView(focus?: string) {
    restore = { view, top, left: sidebar?.scrollTop ?? 0, count: page?.posts.length ?? 0, focus };
  }
  let request = 0;
  $effect(() => {
    const scope = JSON.stringify([view, query, revision, refresh]);
    if (scope !== selectionScope) {
      selectionScope = scope;
      selected = new Set();
    }
    untrack(() => closePreview(false));
    const id = ++request;
    const params = { view, query, recent };
    const previous = restore?.view === view ? restore : undefined;
    restore = undefined;
    page = undefined;
    images = new Map();
    dialog.close();
    error = '';
    top = 0;
    const timer = setTimeout(
      () =>
        void restorePages(async (offset) => {
          if (request !== id) throw new Error('stale');
          return api.bookmarks({ op: 'bookmark_list', ...params, offset });
        }, previous?.count ?? 0).then(
          async (result) => {
            if (request !== id) return;
            page = result;
            if (previous) {
              await tick();
              if (id !== request || !scroll) return;
              scroll.scrollTop = previous.top;
              top = scroll.scrollTop;
              if (sidebar) sidebar.scrollTop = previous.left;
              await tick();
              if (previous.focus && id === request) {
                const item = Array.from(
                  scroll?.querySelectorAll<HTMLButtonElement>('[data-bookmark]') ?? [],
                ).find((node) => node.dataset.bookmark === previous.focus);
                item?.focus({ preventScroll: true });
              } else if (selecting && id === request) {
                selectionButton?.focus({ preventScroll: true });
              }
            }
            if (showRules) {
              showRules = false;
              await tick();
              open('rules');
            }
          },
          (e) => {
            if (request === id) error = describe(e);
          },
        ),
      query ? 140 : 0,
    );
    return () => {
      ++request;
      clearTimeout(timer);
    };
  });
  function toggleSelectionMode() {
    if (!selecting) closePreview(false);
    selecting = !selecting;
    selected = new Set();
  }
  function toggleBookmark(key: string) {
    const next = new Set(selected);
    if (!next.delete(key)) next.add(key);
    selected = next;
  }
  async function selectAll() {
    if (!page?.total || busy) return;
    const id = request;
    busy = true;
    error = '';
    try {
      const result = await api.bookmarks({
        op: 'bookmark_keys',
        revision: page.revision,
        view,
        query,
      });
      if (request === id) selected = new Set(result.keys);
    } catch (e) {
      if (request === id) error = describe(e);
    } finally {
      busy = false;
    }
  }
  async function confirmRemoval(fromFolder: boolean) {
    if (!page || busy || !selected.size || (fromFolder && !current)) return;
    confirmation = {
      revision: page.revision,
      view,
      query,
      keys: [...selected],
      from_folder: fromFolder,
      folderName: current?.name ?? '',
    };
    open('remove_selected');
    await tick();
    cancelButton?.focus();
  }
  async function removeSelected() {
    if (!confirmation || busy) return;
    const { revision, view, query, keys, from_folder } = confirmation;
    busy = true;
    try {
      await api.bookmarks({ op: 'bookmark_remove', revision, view, query, keys, from_folder });
      rememberView();
      dialog.close();
      refresh++;
    } catch (e) {
      rememberView();
      dialog.close();
      refresh++;
      await tick();
      error = describe(e);
    } finally {
      busy = false;
    }
  }
  async function exchange() {
    if (!page || busy) return;
    busy = true;
    try {
      await api.bookmarks({
        op: mode === 'import' ? 'bookmark_import' : 'bookmark_export',
        revision: page.revision,
      });
      rememberView();
      dialog.close();
      refresh++;
    } catch (e) {
      error = describe(e);
      dialog.close();
    } finally {
      busy = false;
    }
  }
  async function more() {
    if (!page || busy) return;
    const before = page;
    busy = true;
    try {
      const next = await api.bookmarks({
        op: 'bookmark_list',
        view,
        query,
        recent,
        offset: before.posts.length,
      });
      if (
        page === before &&
        next.revision === before.revision &&
        next.inspection === before.inspection
      )
        page = { ...next, posts: [...before.posts, ...next.posts] };
    } catch (e) {
      error = describe(e);
    } finally {
      busy = false;
    }
  }
  let mediaVersion = 0;
  const keys = $derived(JSON.stringify(visible.map((item) => item.key)));
  $effect(() => {
    const snapshot = page?.revision;
    const list = JSON.parse(keys) as string[];
    const ticket = ++mediaVersion;
    if (!snapshot) return;
    const timer = setTimeout(
      () =>
        void api.bookmarks({ op: 'bookmark_visible', revision: snapshot, keys: list }).then(
          (reply) => {
            if (ticket === mediaVersion)
              images = new Map(list.map((key, i) => [key, reply.images[i] ?? null]));
          },
          (e) => {
            if (ticket === mediaVersion) error = describe(e);
          },
        ),
      35,
    );
    return () => {
      ++mediaVersion;
      clearTimeout(timer);
    };
  });
  function focusCard(key: string) {
    const buttons = scroll?.querySelectorAll<HTMLButtonElement>('[data-bookmark]') ?? [];
    const card = Array.from(buttons).find((button) => button.dataset.bookmark === key);
    (card ?? selectionButton)?.focus({ preventScroll: true });
  }
  function inspect(key: string) {
    if (!page || (inspected === key && !previewError)) return;
    const revision = page.inspection;
    inspected = key;
    preview = undefined;
    previewError = '';
    void focus.load(
      () => api.bookmarks({ op: 'bookmark_inspect', revision, key }),
      (result) => (preview = result),
      (error) => (previewError = describe(error)),
    );
  }
  function closePreview(returnFocus = true) {
    if (!inspected) return;
    const key = inspected;
    focus.clear();
    inspected = '';
    preview = undefined;
    previewError = '';
    if (page)
      void api
        .bookmarks({ op: 'bookmark_inspect', revision: page.inspection, key: null })
        .catch(() => {});
    if (returnFocus) focusCard(key);
  }
  function managePost(key: string, trigger: HTMLElement) {
    if (selecting) return;
    menuTrigger = trigger;
    open('post', key);
  }
  function open(kind: string, key = '') {
    mode = kind;
    error = '';
    chosen = key;
    target = tree.find((f) => f.id !== view)?.id ?? '';
    name = kind === 'rename' ? (current?.name ?? '') : '';
    parent = kind === 'create' || kind === 'rules' ? (current?.id ?? '') : (current?.parent ?? '');
    tag = '';
    site = '';
    dialog.showModal();
  }
  async function edit(action: BookmarkEdit | undefined) {
    if (!action || !page || busy) return;
    busy = true;
    error = '';
    try {
      await api.bookmarks({ op: 'bookmark_edit', revision: page.revision, edit: action });
      rememberView(action.kind === 'order' ? action.key : active?.key);
      if (action.kind === 'delete_folder') view = current?.parent ?? 'unsorted';
      dialog.close();
      refresh++;
    } catch (e) {
      dialog.close();
      refresh++;
      await tick();
      error = describe(e);
    } finally {
      busy = false;
    }
  }
  function moveFolder(id: string, parent: string | null, index = 2147483647) {
    void edit({ kind: 'move_folder', id, parent, index });
  }
  function start(e: DragEvent, kind: 'folder' | 'post', id: string) {
    drag = { kind, id };
    e.dataTransfer?.setData('text/plain', kind);
  }
  function drop(e: DragEvent, destination: string) {
    e.preventDefault();
    const source = drag;
    drag = undefined;
    if (!source || busy) return;
    if (source.kind === 'post') {
      void edit(transfer(source.id, view, destination));
      return;
    }
    if (destination === 'all' || source.id === destination) return;
    const dest = tree.find((f) => f.id === destination);
    if (dest && tree.find((f) => f.id === source.id)?.parent === dest.parent && !e.shiftKey) {
      moveFolder(
        source.id,
        dest.parent,
        tree.filter((f) => f.parent === dest.parent).findIndex((f) => f.id === destination),
      );
    } else moveFolder(source.id, dest?.id ?? null);
  }
  function order(key: string, target?: string) {
    if (manual && target && key !== target) void edit({ kind: 'order', key, target, view });
  }
  function tileDrop(e: DragEvent, item: Item) {
    e.preventDefault();
    if (item.folder) drop(e, item.folder);
    else if (drag?.kind === 'post') order(drag.id, item.key);
    drag = undefined;
  }
</script>

<div class="library" class:inspecting={!!inspected}>
  {#if page}
    <aside bind:this={sidebar}>
      {#each ['unsorted', 'all'] as key}
        <button
          class:active={view === key}
          onclick={() => (view = key)}
          ondragover={(e) => e.preventDefault()}
          ondrop={(e) => drop(e, key)}
        >
          <span>{t(key === 'all' ? 'bmAll' : 'bmLibraryRoot')}</span><small>
            {key === 'all' ? page.all : page.unsorted}
          </small>
        </button>
      {/each}
      <header>
        <strong>{t('bmFolders')}</strong><button
          title={t('bmNew')}
          aria-label={t('bmNew')}
          onclick={() => open('create')}
        >
          +
        </button>
      </header>
      {#each tree as f (f.id)}
        <button
          class:active={view === f.id}
          style:padding-left={0.6 + Math.min(f.depth, 7) * 0.95 + 'rem'}
          title={f.path}
          onclick={() => (view = f.id)}
          draggable="true"
          ondragstart={(e) => start(e, 'folder', f.id)}
          ondragend={() => (drag = undefined)}
          ondragover={(e) => e.preventDefault()}
          ondrop={(e) => drop(e, f.id)}
        >
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.6"
            aria-hidden="true"
          >
            <path d="M3 6q0-2 2-2h5l2 3h7q2 0 2 2v9q0 2-2 2H5q-2 0-2-2Z" />
          </svg>
          <span>{f.name}</span><small>{f.count}</small>
        </button>
      {/each}
      <footer>
        <button onclick={() => open('import')}>{t('bmImport')}…</button><button
          onclick={() => open('export')}
        >
          {t('bmExport')}…
        </button>
        <button onclick={() => open('rules')}>{t('bmRules')}</button>
      </footer>
    </aside>
    <section>
      <header>
        <h2>{current?.name ?? t(view === 'all' ? 'bmAll' : 'bmLibraryRoot')}</h2>
        {#if current}<button aria-label={t('bmFolders')} onclick={() => open('manage')}>
            •••
          </button>{/if}
        <small>{page.total}</small>
        <button
          bind:this={selectionButton}
          disabled={busy || (!selecting && !page.total)}
          onclick={toggleSelectionMode}
        >
          {t(selecting ? 'bmDoneSelecting' : 'bmSelect')}
        </button>
        <select aria-label={t('bmPosts')} bind:value={recent}>
          <option value={true}>{t('bmRecent')}</option><option value={false}>
            {t('bmManual')}
          </option>
        </select>
      </header>
      {#if selecting}
        <div class="selection">
          <span role="status">{t('bmCount', { count: selected.size })}</span>
          <button disabled={busy || !page.total} onclick={selectAll}>
            {t('bmSelectAll', { count: page.total })}
          </button>
          <button disabled={busy || !selected.size} onclick={() => (selected = new Set())}>
            {t('bmClearSelection')}
          </button>
          {#if current}
            <button disabled={busy || !selected.size} onclick={() => confirmRemoval(true)}>
              {t('bmRemoveLink')}
            </button>
          {/if}
          <button disabled={busy || !selected.size} onclick={() => confirmRemoval(false)}>
            {t('bmDeleteSelected')}
          </button>
        </div>
      {/if}
      {#if error}<span role="alert">
          {error}<button onclick={() => refresh++}>{t('settings.retry')}</button>
        </span>{/if}
      <div
        class="scroll"
        bind:this={scroll}
        bind:clientWidth={width}
        bind:clientHeight={height}
        onscroll={() => (top = scroll?.scrollTop ?? 0)}
      >
        {#if !items.length}<p>{t('bmNoPosts')}</p>{/if}
        <div style:height={range.height + 'px'}>
          <div
            class="tiles"
            style:grid-template-columns={'repeat(' + range.columns + ',minmax(0,1fr))'}
            style:transform={'translateY(' + range.offset + 'px)'}
          >
            {#each visible as item (item.key)}
              {@const uri = images.get(item.key)}
              <button
                class:folder={!!item.folder}
                class:selected={selecting ? selected.has(item.key) : inspected === item.key}
                aria-pressed={!item.folder
                  ? selecting
                    ? selected.has(item.key)
                    : inspected === item.key
                  : undefined}
                disabled={selecting && busy && !item.folder}
                class="bookmark"
                data-bookmark={item.key}
                style:height={range.size - 6 + 'px'}
                title={item.label}
                onclick={() => {
                  if (item.folder) view = item.folder;
                  else if (selecting) toggleBookmark(item.key);
                  else inspect(item.key);
                }}
                oncontextmenu={(event) => {
                  if (!item.post || selecting) return;
                  event.preventDefault();
                  managePost(item.key, event.currentTarget);
                }}
                onkeydown={(event) => {
                  if (
                    item.post &&
                    !selecting &&
                    (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10'))
                  ) {
                    event.preventDefault();
                    managePost(item.key, event.currentTarget);
                  } else if (event.key === 'Escape' && inspected) {
                    event.stopPropagation();
                    closePreview();
                  }
                }}
                draggable={!selecting}
                ondragstart={(e) =>
                  start(e, item.folder ? 'folder' : 'post', item.folder ?? item.key)}
                ondragend={() => (drag = undefined)}
                ondragover={(e) => e.preventDefault()}
                ondrop={(e) => tileDrop(e, item)}
              >
                {#if uri}<img
                    draggable="false"
                    alt={item.label}
                    src={uri}
                    onerror={() => {
                      if (images.get(item.key) === uri)
                        images = new Map(images).set(item.key, null);
                    }}
                  />
                {:else}<small>{uri === null ? t('bmNoPreview') : t('settings.loading')}</small>{/if}
                <span>{item.label}</span>
              </button>
            {/each}
          </div>
        </div>
        {#if page.total > page.posts.length}<button disabled={busy} onclick={more}>
            {t('bmMore')}
          </button>{/if}
      </div>
    </section>
    {#if inspected}
      {#key inspected}
        <PostPreview
          key={inspected}
          {api}
          {preview}
          error={previewError}
          close={() => closePreview()}
          manage={(trigger) => managePost(inspected, trigger)}
        />
      {/key}
    {/if}
  {:else if error}<span role="alert">
      {error}<button onclick={() => refresh++}>{t('settings.retry')}</button>
    </span>{:else}{t('settings.loading')}{/if}
</div>
<dialog
  bind:this={dialog}
  aria-label={t('settings.startup.bookmarks')}
  oncancel={(event) => {
    if (mode === 'remove_selected' && busy) event.preventDefault();
  }}
  onclose={() => {
    if (!dialog.open) {
      confirmation = undefined;
      if (menuTrigger?.isConnected) menuTrigger.focus({ preventScroll: true });
      menuTrigger = undefined;
    }
  }}
>
  {#if page}
    <div class="actions">
      {#if mode === 'create' || mode === 'rename'}
        <h3>{t(mode === 'create' ? 'bmNew' : 'bmRename')}</h3>
        <form
          onsubmit={(e) => {
            e.preventDefault();
            void edit(
              mode === 'create'
                ? { kind: 'create', parent: parent || null, name }
                : { kind: 'rename', id: view, name },
            );
          }}
        >
          <input required aria-label={t('bmName')} placeholder={t('bmName')} bind:value={name} />
          {#if mode === 'create'}{@render parents()}{/if}
          <button disabled={busy || !name.trim()}>{t('bmSave')}</button>
        </form>
      {:else if mode === 'manage' && current}
        <h3>{current.path}</h3>
        <button onclick={() => open('rename')}>{t('bmRename')}</button>
        <button onclick={() => open('create')}>{t('bmNew')}</button>
        <button onclick={() => open('rules')}>{t('bmRules')}</button>
        <label>
          <input
            type="checkbox"
            checked={page.automatic.includes(current.id)}
            disabled={busy}
            onchange={(e) =>
              edit({ kind: 'auto_add', id: current!.id, enabled: e.currentTarget.checked })}
          />
          {t('bmAutoAdd')}
        </label>
        <button onclick={() => edit({ kind: 'cover', id: view, key: null })}>
          {t('bmClearCover')}
        </button>
        <div>
          {@render parents()}<button onclick={() => moveFolder(view, parent || null)}>
            {t('bmMove')}
          </button>
        </div>
        <div>
          <button
            disabled={index <= 0}
            onclick={() => moveFolder(view, current!.parent, index - 1)}
          >
            {t('bmUp')}
          </button>
          <button
            disabled={index >= siblings.length - 1}
            onclick={() => moveFolder(view, current!.parent, index + 1)}
          >
            {t('bmDown')}
          </button>
        </div>
        <button onclick={() => (mode = 'delete_folder')}>{t('bmDelete')}</button>
      {:else if mode === 'import' || mode === 'export'}<h3>
          {t(mode === 'import' ? 'bmImport' : 'bmExport')}
        </h3>
        <p>{t(mode === 'import' ? 'bmImportInfo' : 'bmExportInfo')}</p>
        <button disabled={busy} onclick={exchange}>{t('bmConfirm')}</button>
      {:else if mode === 'rules'}
        <h3>{t('bmRules')}</h3>
        {#each page.rules as r}<div>
            {tree.find((f) => f.id === r.id)?.path} · {r.site ?? t('bmAny')} · {r.tag}
            <button onclick={() => edit({ kind: 'rule', ...r, enabled: false })}>
              {t('bmRemove')}
            </button>
          </div>{/each}
        {#if tree.length}
          <form
            onsubmit={(e) => {
              e.preventDefault();
              void edit({ kind: 'rule', id: parent, tag, site: site || null, enabled: true });
            }}
          >
            <select required aria-label={t('bmFolders')} bind:value={parent}>
              <option value="" disabled>{t('bmFolders')}</option>{#each tree as f}<option
                  value={f.id}
                >
                  {f.path}
                </option>{/each}
            </select>
            <select aria-label={t('bmAny')} bind:value={site}>
              <option value="">
                {t('bmAny')}
              </option>{#each Object.entries(sites) as [id, label]}<option value={id}>
                  {label}
                </option>{/each}
            </select>
            <input required aria-label={t('bmRule')} placeholder={t('bmRule')} bind:value={tag} />
            <button disabled={!parent || !tag.trim() || busy}>{t('bmSave')}</button>
          </form>
        {:else}<button onclick={() => open('create')}>{t('bmNew')}</button>{/if}
      {:else if mode === 'post' && active}
        <h3>{active.key} · {active.rating}</h3>
        <PostTags tags={active.tags} wrap />
        {#if current}
          <button onclick={() => edit({ kind: 'cover', id: view, key: chosen })}>
            {t('bmCover')}
          </button>
          <button onclick={() => edit(transfer(chosen, view, 'unsorted'))}>
            {t('bmRemoveLink')}
          </button>
        {/if}
        {#if target}
          <div>
            <select aria-label={t('bmFolders')} bind:value={target}>
              {#each tree.filter((f) => f.id !== view) as f}<option value={f.id}>
                  {f.path}
                </option>{/each}
            </select>
            <button onclick={() => edit(transfer(chosen, view, target))}>
              {t(view === 'all' ? 'bmLink' : 'bmMove')}
            </button>
          </div>
        {/if}
        {#if manual}<div>
            <button
              disabled={position < 1}
              onclick={() => order(chosen, page?.posts[position - 1]?.key)}
            >
              {t('bmUp')}
            </button><button
              disabled={!page.posts[position + 1]}
              onclick={() => order(chosen, page?.posts[position + 1]?.key)}
            >
              {t('bmDown')}
            </button>
          </div>{/if}
        <button onclick={() => (mode = 'delete')}>{t('bmDeletePost')}</button>
      {:else if mode === 'remove_selected' && confirmation}
        <h3>
          {t(confirmation.from_folder ? 'bmConfirmRemoveSelected' : 'bmConfirmDeleteSelected', {
            count: confirmation.keys.length,
            folder: confirmation.folderName,
          })}
        </h3>
        {#if !confirmation.from_folder}<p>{t('bmKeepDownloads')}</p>{/if}
        <button disabled={busy} onclick={removeSelected}>
          {t(confirmation.from_folder ? 'bmRemoveLink' : 'bmDeleteSelected')}
        </button>
      {:else if mode === 'delete' || mode === 'delete_folder'}
        <h3>
          {mode === 'delete'
            ? t('bmDeletePost') + ' · ' + chosen
            : t('bmDelete') + ' · ' + current?.name}
        </h3>
        {#if mode === 'delete_folder'}<p>{t('bmKeep')}</p>{/if}
        <button
          disabled={busy}
          onclick={() =>
            edit(
              mode === 'delete'
                ? { kind: 'delete', key: chosen }
                : { kind: 'delete_folder', id: view },
            )}
        >
          {t('bmConfirm')}
        </button>
      {/if}
      <button
        bind:this={cancelButton}
        disabled={mode === 'remove_selected' && busy}
        onclick={() => dialog.close()}
      >
        {t('ruleCancel')}
      </button>
    </div>
  {/if}
</dialog>
{#snippet parents()}
  <select aria-label={t('bmFolders')} bind:value={parent}>
    <option value="">
      {t('bmRoot')}
    </option>{#each tree.filter((f) => mode === 'create' || f.id !== view) as f}<option
        value={f.id}
      >
        {f.path}
      </option>{/each}
  </select>
{/snippet}

<style>
  .library {
    display: grid;
    grid-template-columns: clamp(11rem, 21vw, 19rem) minmax(0, 1fr);
    grid-area: 2/1;
    min-height: 0;
  }
  .library.inspecting {
    grid-template-columns: clamp(11rem, 21vw, 19rem) minmax(0, 1fr) clamp(15rem, 34vw, 29rem);
  }
  aside,
  .scroll {
    overflow: auto;
    min-height: 0;
  }
  aside {
    background: var(--surface);
    padding: 0.55rem;
    border-right: 1px solid var(--border);
  }
  aside button,
  header {
    display: flex;
    align-items: center;
    gap: 0.45rem;
  }
  aside > button {
    width: 100%;
    text-align: left;
    background: transparent;
  }
  aside button span,
  .bookmark span,
  h2 {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  aside button:hover,
  .active,
  .bookmark:hover {
    background: var(--surface-active);
  }
  .active {
    color: var(--accent);
  }
  aside svg {
    width: var(--icon-size);
    flex-shrink: 0;
  }
  aside small,
  header select,
  aside header button {
    margin-left: auto;
  }
  aside header,
  footer {
    margin-top: 1rem;
    border-top: 1px solid var(--border);
    padding: 0.45rem 0;
  }
  section {
    min-width: 0;
    display: flex;
    flex-direction: column;
    min-height: 0;
    padding: 0 0.85rem;
  }
  header {
    min-height: 3.3rem;
  }
  h2,
  h3 {
    font-size: 1.07rem;
    margin: 0;
  }
  small {
    color: var(--muted);
  }
  .scroll {
    flex: 1;
  }
  .tiles {
    display: grid;
    gap: 6px;
    padding: 0 6px;
  }
  .bookmark {
    display: grid;
    grid-template-rows: minmax(0, 1fr) auto;
    gap: 0.3rem;
    min-width: 0;
    padding: 0 0 0.25rem;
    background: transparent;
  }
  .bookmark small {
    align-self: center;
  }
  .bookmark span {
    font-size: 0.8rem;
    padding: 0 0.5rem;
  }
  .selection {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.4rem;
    padding-bottom: 0.45rem;
  }
  .bookmark.selected {
    background: var(--surface-active);
    color: var(--accent);
    box-shadow: inset 0 0 0 2px var(--accent);
  }
  .bookmark.folder {
    background: var(--surface);
    color: var(--accent);
  }
  img {
    object-fit: contain;
    width: 100%;
    height: 100%;
    min-height: 0;
    pointer-events: none;
  }
  dialog {
    background: var(--surface);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    width: min(27rem, 90vw);
    overflow-wrap: anywhere;
  }
  dialog::backdrop {
    background: #0009;
  }
  .actions,
  form {
    display: grid;
    gap: 0.65rem;
    min-width: 0;
    grid-template-columns: minmax(0, 1fr);
  }
  .actions div {
    display: flex;
    gap: 0.45rem;
    align-items: center;
    flex-wrap: wrap;
  }
  p {
    max-height: 28vh;
    overflow: auto;
  }
  input,
  select {
    font: inherit;
    background: var(--surface-active);
    color: inherit;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    padding: 0.45rem;
    min-width: 0;
    max-width: 100%;
  }
  [role='alert'] {
    color: var(--error);
  }
</style>
