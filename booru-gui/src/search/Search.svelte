<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { BridgeFailure, type Client, type ClientUpdate } from '../bridge/client';
  import type { Ratings, Site, Suggestions, Job, SearchPost } from '../bridge/types';
  import { actionLabel, bindingLabel, fullscreen, settings } from '../actions/registry';
  import { isEditing, resolveKey, SoloAlt } from '../actions/keyboard';
  import logo from '../assets/boorur-logo.svg?no-inline';
  import { t } from '../text/catalog';
  import type { Entry, Resumed } from '../bridge/types';
  import { en } from '../text/en';
  import { bridgeErrors } from '../text/bridge';
  import { describe, sites, text } from '../text/search';
  import { Feed, initial, type Snapshot } from './feed';
  import { available, selected as selectedRatings } from './tags';
  import { settingsText } from '../text/settings';
  import TagField from './TagField.svelte';
  import Gallery from '../gallery/Gallery.svelte';

  import { labels as dl } from '../text/downloads';
  import { active } from '../downloads/jobs';
  import Downloads from '../downloads/Downloads.svelte';
  import PostPanel from '../post/PostPanel.svelte';

  interface Props {
    jobs: Job[];
    api: Client;
    start: { site: Site; fresh: boolean };
    listen: (handler: (event: ClientUpdate) => void) => () => void;
    downloadFolder: string | null | undefined;
  }
  let { jobs, api, start, listen, downloadFolder }: Props = $props();

  import TabBar from '../tabs/TabBar.svelte';
  import { Navigation, type Operation } from '../tabs/model';
  import { resolvePointer } from '../actions/pointer';
  const navigation = new Navigation();
  const drafts = new Map<string, string>();
  let entries = $state.raw<Entry[]>([]);
  let currentTab = $state('');
  let gallery = $state<Gallery>();
  let transitioning = $state(false);
  let locked = $derived(entries.find((x) => x.key === currentTab)?.private ?? false);
  let keys = $derived(entries.map((x) => x.key));
  let popup = $state<{ key: string; x: number; y: number }>();
  function context(e: MouseEvent, key: string) {
    e.preventDefault();
    popup = {
      key,
      x: Math.max(0, Math.min(e.clientX, innerWidth - 280)),
      y: Math.min(e.clientY, innerHeight / 3),
    };
  }
  function reorder(order: string[]) {
    entries = order.map((key) => entries.find((x) => x.key === key)!);
    return api.reorder(order);
  }
  function move(from: string, to: string) {
    if (from === to || !keys.includes(from) || transitioning) return;
    const order = keys.filter((x) => x !== from);
    order.splice(keys.indexOf(to), 0, from);
    void reorder(order).catch((e) => (settingsIssue = describe(e)));
  }
  function tagClick(tag: string, e: MouseEvent) {
    const action = resolvePointer(e, 'tags');
    if (action === 'tags.openBackground' || action === 'tags.openNow')
      command('new', currentTab, [tag], action === 'tags.openBackground');
    else if (!e.altKey && !e.ctrlKey && !e.metaKey)
      input = [input.trim(), (e.shiftKey ? '-' : '') + tag].filter(Boolean).join(' ');
  }
  let chain = Promise.resolve();
  function command(op: Operation, key?: string, query: string[] = [], background = false) {
    popup = undefined;
    menu = false;
    chain = chain
      .then(async () => {
        if (disposed || !currentTab) return;
        transitioning = true;
        settingsIssue = '';
        const source = key ?? currentTab;
        const item = entries.find((x) => x.key === source);
        if (!item) return;
        drafts.set(currentTab, input);
        await gallery?.remember().catch(() => {});
        async function activate(target: string) {
          if (target === currentTab) return;
          present(await api.activate(target));
        }
        async function create(parent: Entry, site: Site, privateMode: boolean) {
          const result = await api.draftTab(site, query, privateMode);
          entries = result.entries;
          const added = entries.at(-1)!.key;
          await reorder(
            navigation.child(
              entries.map((x) => x.key),
              parent.key,
              added,
            ),
          );
          if (!background) await activate(added);
        }
        async function unload(target: string) {
          const tab = entries.find((x) => x.key === target);
          if (!tab || tab.unloaded || tab.pending || target === currentTab) return;
          try {
            await api.unload(target);
            dim(target);
          } catch (e) {
            if (!(e instanceof BridgeFailure && e.detail.code === 'stale')) throw e;
          }
        }
        switch (op) {
          case 'activate':
            await activate(source);
            break;
          case 'next': {
            const k = navigation.next(keys, currentTab);
            if (k) await activate(k);
            break;
          }
          case 'close':
          case 'unload': {
            if (source === currentTab) {
              const target = navigation.successor(keys, source);
              if (target) await activate(target);
              else if (op === 'close') await create(item, site, item.private);
              else return;
            }
            if (op === 'unload') await unload(source);
            else {
              const result = await api.dropTab(source);
              if (result.truncated) settingsIssue = t('largeTab');
              entries = entries.filter((x) => x.key !== source);
              navigation.forget(source);
              drafts.delete(source);
            }
            break;
          }
          case 'others':
            await activate(source);
            for (const k of keys) await unload(k);
            break;
          case 'duplicate': {
            await activate(source);
            const value = input;
            const copy = await api.duplicateTab();
            drafts.set(copy.tab, value);
            present(copy);
            await reorder(
              navigation.child(
                entries.map((x) => x.key),
                source,
                copy.tab,
              ),
            );
            break;
          }
          case 'reopen':
            try {
              present(await api.reopenTab());
            } catch (e) {
              present(await api.resume());
              if (e instanceof BridgeFailure && e.detail.code === 'stale')
                settingsIssue = t('noClosed');
              else throw e;
            }
            break;
          default:
            await create(
              item,
              op === 'new' || op === 'ordinary' || op === 'private' ? (item.site ?? site) : op,
              op === 'private' || (op !== 'ordinary' && item.private),
            );
        }
      })
      .catch((e) => {
        settingsIssue = describe(e);
      })
      .finally(() => (transitioning = false));
  }
  function dim(key: string) {
    entries = entries.map((x) => (x.key === key ? { ...x, unloaded: true } : x));
  }
  let input = $state('');
  let position = $state.raw<{ anchor: string | null; offset: number }>();
  function present(result: Resumed) {
    entries = result.entries;
    operation++;
    suggestionRequest++;
    warming = undefined;
    busy = false;
    currentTab = result.tab;
    navigation.visit(currentTab);
    const item = entries.find((x) => x.key === currentTab)!;
    site = item.site ?? start.site;
    policy = result.ratings;
    opened = result.opened ? site : undefined;
    tags = item.tags;
    input = drafts.get(currentTab) ?? tags.join(' ');
    preferred = result.width ?? 380;
    selected = result.posts.find((p) => p.post.number === result.selected);
    position = { anchor: result.anchor, offset: result.offset };
    sample = undefined;
    error = '';
    requestedFeed = hasSearch = result.opened;
    feed?.restore(result.posts, !!result.after);
    if (item.pending) search(tags);
  }
  async function initialize() {
    try {
      const result = await api.startupTabs();
      if (disposed) return;
      present(result);
      if (start.fresh && !result.opened) void configure(start.site, true);
    } catch {
      settingsIssue = t('restoreFailed');
      if (!disposed) present(await api.resume());
    }
  }
  let selected = $state.raw<SearchPost>();
  let sample = $state<string | null>();
  let downloads = $state(false);
  let preferred = $state(380);
  let space = $state(0);
  let quit: HTMLDialogElement;
  let quitError = $state('');
  let quitting = $state(false);
  let nav: HTMLButtonElement;
  const alt = new SoloAlt();
  let menu = $state(false);
  let menuDownloads = $state<HTMLButtonElement>();
  let previousFocus: HTMLElement | null = null;
  const count = $derived(jobs.filter(active).length);

  function choose(index?: number) {
    const target = index === undefined ? undefined : view.posts[index];
    if (target?.selection !== selected?.selection) sample = undefined;
    selected = target;
  }

  function showQueue(show: boolean) {
    downloads = show;
    if (show) menu = false;
    sample = undefined;
    if (!show) void tick().then(() => nav.focus());
  }
  function keydown(event: KeyboardEvent) {
    alt.keydown(event);
    if (quit?.open || (menu && event.target === menuDownloads)) return;
    if (resolveKey(event, isEditing(event.target), 'panel') !== 'panel.dismiss') return;
    if (!downloads && !selected) return;
    event.preventDefault();
    if (downloads) showQueue(false);
    else choose();
  }

  async function keyup(event: KeyboardEvent) {
    if (alt.keyup(event, isEditing(event.target), downloads || quit?.open) !== 'menu.toggle')
      return;
    event.preventDefault();
    if (menu) {
      menu = false;
      previousFocus?.focus();
    } else {
      previousFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      menu = true;
      await tick();
      menuDownloads?.focus();
    }
  }
  async function stop() {
    quitting = true;
    try {
      await api?.cancelAndQuit();
    } catch (e) {
      quitting = false;
      quitError = describe(e);
    }
  }

  let feed = $state.raw<Feed>();
  let view = $state.raw<Snapshot>(initial);
  let messages = $state.raw(new Map<string, string>());
  let cacheWarning = $state(false);
  let site = $state<Site>('yande.re');
  let policy = $state.raw<Ratings>('default');
  let suggestions = $state.raw<Suggestions>();
  let busy = $state(false);
  let hasSearch = $state(false);
  let credentialsRequired = $state(false);
  let settingsIssue = $state('');
  let requestedFeed = false;
  let opened: Site | undefined;
  let operation = 0;
  let suggestionRequest = 0;
  let warming: { site: Site; ready: Promise<boolean> } | undefined;
  let error = $state('');
  let tags: string[] = [];
  let disposed = false;
  let retry = $state<() => void>(() => {});
  const choices = $derived(available(site));

  function runSearch(query: string[], recordHistory = false) {
    position = undefined;
    hasSearch = true;
    requestedFeed = true;
    choose();
    tags = query;
    entries = entries.map((x) => (x.key === currentTab ? { ...x, site, tags: query } : x));
    messages = new Map();
    cacheWarning = false;
    void api.visible([]).catch(() => {});
    void feed?.start(tags, recordHistory);
  }

  async function configure(target: Site, run = false, history = false, quiet = false) {
    const current = ++operation;
    if (run) requestedFeed = true;
    busy = !quiet;
    credentialsRequired = false;
    error = '';
    site = target;
    entries = entries.map((x) => (x.key === currentTab ? { ...x, site } : x));
    retry = () => {
      void configure(target, run, history);
    };
    try {
      await api.chooseSite(target);
      if (disposed || current !== operation) return false;
      const currentPolicy = await api.open(target);
      if (disposed || current !== operation) return false;
      policy = currentPolicy;
      opened = target;
      if (run) runSearch(tags, history);
      return true;
    } catch (reason) {
      if (disposed || current !== operation) return false;
      opened = undefined;
      error = describe(reason);
      credentialsRequired =
        reason instanceof BridgeFailure && reason.detail.code === 'credentials_required';
      return false;
    } finally {
      if (current === operation) busy = false;
    }
  }

  function search(query: string[]) {
    tags = query;
    if (opened === site) runSearch(query, true);
    else if (warming?.site === site) {
      const current = operation;
      void warming.ready.then((ready) => {
        if (ready && operation === current && !disposed) runSearch(query, true);
      });
    } else void configure(site, true, true);
  }

  async function openSettings() {
    settingsIssue = '';
    try {
      await api.openSettings();
    } catch (reason) {
      settingsIssue = describe(reason);
    }
  }

  async function suggest(prefix: string) {
    const request = ++suggestionRequest;
    suggestions = undefined;
    if (!prefix) return;
    if (opened !== site) {
      if (warming?.site !== site) {
        const ready = configure(site, false, false, true);
        warming = { site, ready };
        void ready.then(() => {
          if (warming?.ready === ready) warming = undefined;
        });
      }
      if (!(await warming.ready)) return;
    }
    if (!disposed && request === suggestionRequest) void api.suggest(prefix).catch(() => {});
  }

  onMount(() => {
    feed = new Feed(api, (snapshot) => (view = snapshot));
    site = start.site;
    const unlisten = listen((event) => {
      if (disposed) return;
      if (event.kind === 'save_failed') {
        settingsIssue = t('saveFailed');
        quitting = false;
        quit.close();
      } else if (event.kind === 'sample') {
        if (!downloads && event.selection === selected?.selection) sample = event.uri;
      } else if (event.kind === 'confirm_quit') {
        if (!quit.open) quit.showModal();
      } else if (event.kind === 'switch_site') {
        if (site !== event.site || !opened) void configure(event.site, requestedFeed);
      } else if (event.kind === 'account_saved') {
        if (site === 'gelbooru') void configure(site, requestedFeed);
      } else if (event.kind === 'reset') {
        if (event.ratings !== undefined) policy = event.ratings;
        choose();
        feed?.reset();
        suggestions = undefined;
        messages = new Map();
        cacheWarning = false;
        if (event.refresh && opened && !busy && hasSearch) {
          const version = operation;
          void tick().then(() => {
            if (version === operation && !disposed) runSearch(tags);
          });
        }
      } else if (event.kind === 'suggestions') suggestions = event.state;
      else if (event.kind === 'thumbnails') {
        const failures = new Map<string, string>();
        for (const card of event.cards) {
          if (card.state.status === 'failed')
            failures.set(card.selection, bridgeErrors[card.state.error.code]);
        }
        messages = failures;
        cacheWarning = event.cards.some((card) => card.cache_errors.length > 0);
      }
    });
    const timer = setInterval(() => {
      if (!transitioning && entries.length > 1)
        void api
          .sweep()
          .then((r) => {
            if (r.tab) dim(r.tab);
          })
          .catch((e) => {
            if (!(e instanceof BridgeFailure && e.detail.code === 'stale'))
              settingsIssue = describe(e);
          });
    }, 3000);
    void initialize().catch((e) => (settingsIssue = describe(e)));
    return () => {
      clearInterval(timer);
      disposed = true;
      unlisten();
    };
  });
</script>

<svelte:window
  onkeydown={keydown}
  onkeyup={keyup}
  onblur={() => alt.cancel()}
  onpointerdown={() => alt.cancel()}
/>
{#if menu && !downloads}
  <nav aria-label={text.commands}>
    <button bind:this={menuDownloads} disabled={!api} onclick={() => showQueue(true)}>
      {dl.downloads}
    </button>
  </nav>
{/if}
<main class="search" class:covered={downloads} inert={downloads}>
  <aside>
    {#if entries.length > 1}<TabBar
        {entries}
        current={currentTab}
        {context}
        {command}
        {move}
      />{/if}
    {#if popup}<button onclick={() => command('close', popup?.key)}>{t('closeTab')}</button>{/if}
    <h1>
      <img class="brand" src={logo} alt="" />
      {en.title}
    </h1>
    <div class="site">
      <button class="settings" aria-label={actionLabel(settings)} onclick={openSettings}>
        <svg
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="1.5"
          aria-hidden="true"
        >
          <path
            d="m10 3-.8 2.4-2 .9L5 5.2 3.2 8.3l1.9 1.7v2.3l-1.9 1.8L5 17.2l2.2-.9 2 .9.8 2.4h3.6l.8-2.4 2-.9 2.2.9 1.8-3.1-1.8-1.8V10l1.8-1.7-1.8-3.1-2.2 1.1-2-.9-.8-2.4Z"
          />
          <circle cx="11.8" cy="11.3" r="3" />
        </svg>
        {actionLabel(settings)}
      </button>
      <span>{sites[site]}</span>
    </div>
    {#if settingsIssue}<span class="settings-issue" role="alert">{settingsIssue}</span>{/if}
    <TagField
      {locked}
      bind:value={input}
      disabled={busy || !!error}
      {suggestions}
      {suggest}
      submit={search}
    />
    <button
      class="download-nav"
      data-downloads
      bind:this={nav}
      disabled={!api}
      onclick={() => showQueue(true)}
    >
      <svg
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        aria-hidden="true"
      >
        <path d="M12 3v12m-5-5 5 5 5-5M4 16v5h16v-5" />
      </svg>
      {dl.downloads}
      {#if count}<span>{count}</span>{/if}
    </button>
    <footer>
      <div>
        {text.count(view.posts.length)}
        {#if view.skipped}
          · {text.skipped(view.skipped)}{/if}
      </div>
      {#if cacheWarning}<div>{text.cache}</div>{/if}
      <div><kbd>{bindingLabel(fullscreen)}</kbd> {actionLabel(fullscreen)}</div>
    </footer>
  </aside>
  <div class="workspace" bind:clientWidth={space}>
    <section>
      {#if error}
        <div class="notice" role="alert">
          {error}
          <button onclick={credentialsRequired ? openSettings : retry}>
            {credentialsRequired ? settingsText.accountRequired : text.retry}
          </button>
        </div>
      {:else if hasSearch && feed}
        {#key view.generation}
          <Gallery
            bind:this={gallery}
            initialPosition={position}
            {preferred}
            {api}
            {feed}
            {view}
            {messages}
            focus={selected?.selection}
            {choose}
            paused={downloads}
            empty={choices.some((r) => selectedRatings(policy).includes(r))
              ? text.empty
              : text.none}
          />
        {/key}
      {:else if busy}<div class="notice">{text.loading}</div>{/if}
    </section>
    {#if api && selected}
      <PostPanel
        {tagClick}
        {api}
        post={selected}
        {jobs}
        {space}
        bind:preferred
        message={messages.get(selected.selection)}
        sample={downloads ? undefined : sample}
        close={() => choose()}
      />
    {/if}
  </div>
</main>
{#if downloads && api}
  <Downloads {api} {jobs} {downloadFolder} back={() => showQueue(false)} />
{/if}
<dialog
  bind:this={quit}
  onclose={() => {
    if (!quitting)
      void api?.keepRunning().catch((e) => {
        error = describe(e);
      });
  }}
  aria-labelledby="confirm"
  oncancel={(e) => {
    if (quitting) e.preventDefault();
  }}
>
  <h2 id="confirm">{dl.confirm}</h2>
  <p>{dl.prompt}</p>
  <button disabled={quitting} onclick={() => quit.close()}>{dl.keep}</button>
  <button disabled={quitting} onclick={stop}>{quitting ? dl.finishing : dl.quit}</button>
  {#if quitError}<div role="alert">{quitError}</div>{/if}
</dialog>

<style>
  nav {
    position: fixed;
    top: 0;
    inset-inline: 0;
    z-index: 4;
    background: var(--surface);
    border-bottom: 1px solid var(--border);
    padding: var(--space-1);
  }
  nav button {
    background: var(--surface);
    color: var(--text);
    font: inherit;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    padding: var(--space-1) var(--space-3);
  }

  .covered {
    visibility: hidden;
  }
  .workspace {
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    grid-template-rows: minmax(0, 1fr);
  }
  .search .download-nav {
    margin-top: auto;
    display: flex;
    align-items: center;
    gap: 10px;
    font-weight: 600;
    background: var(--surface-active);
  }
  .download-nav svg {
    width: var(--icon-size);
  }
  .download-nav span {
    margin-left: auto;
    color: var(--accent);
  }
  dialog {
    max-width: 430px;
    border: 1px solid var(--border);
    border-radius: 8px;
    color: var(--text);
    background: var(--surface);
    padding: 24px;
  }
  dialog h2 {
    margin: 0;
  }
  dialog::backdrop {
    background: #0009;
  }
  .search {
    height: 100vh;
    display: grid;
    grid-template-columns: clamp(218px, 22vw, 276px) minmax(0, 1fr);
    grid-template-rows: minmax(0, 1fr);
  }
  aside {
    display: flex;
    flex-direction: column;
    gap: var(--space-6);
    padding: var(--space-6) 1.25rem;
    overflow: auto;
    background: var(--surface);
    border-right: 1px solid var(--border);
  }
  h1 {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: 1.4375rem;
    margin: 0;
    font-weight: 650;
    letter-spacing: -0.6px;
  }
  .brand {
    width: var(--control-height);
    height: var(--control-height);
  }
  .site,
  .site .settings {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .site .settings svg {
    width: var(--icon-size);
  }
  .settings-issue {
    color: var(--error);
  }
  .site > span {
    color: var(--muted);
  }
  .search :global(label) {
    font-weight: 600;
  }
  .search :global(input[type='text']),
  .search :global(button),
  dialog button,
  :global(.downloads button) {
    color: var(--text);
    background: var(--canvas);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    font: inherit;
    padding: var(--space-1) var(--space-2);
    min-height: var(--control-height);
  }
  .search :global(input[type='text']) {
    min-height: var(--search-height);
  }
  .search :global(input[type='text']) {
    width: 100%;
    min-width: 0;
  }
  .search :global(input::placeholder) {
    color: var(--muted);
  }
  .search :global(button),
  dialog button,
  :global(.downloads button) {
    cursor: pointer;
  }
  .search :global(button:hover:not(:disabled)),
  dialog button:hover,
  :global(.downloads button:hover:not(:disabled)) {
    border-color: var(--accent);
  }
  .search :global(:disabled),
  dialog button:disabled,
  :global(.downloads button:disabled) {
    opacity: 0.6;
    cursor: default;
  }
  footer {
    border-top: 1px solid var(--border);
    padding-top: 16px;
    display: grid;
    gap: 10px;
    color: var(--muted);
    font-size: var(--text-sm);
  }
  kbd {
    font: inherit;
    border: 1px solid var(--border);
    border-radius: 4px;
    padding: 2px 5px;
    margin-right: 4px;
  }
  section {
    min-height: 0;
    padding: 16px 16px 0;
  }
  .notice {
    height: 100%;
    display: flex;
    gap: 12px;
    align-items: center;
    justify-content: center;
  }
  @media (max-height: 650px) {
    aside {
      gap: 16px;
      padding: 14px 16px;
    }
    footer {
      gap: 4px;
      padding-top: 8px;
    }
  }
</style>
