<script lang="ts">
  import { feedActionAvailable } from '../actions/availability';
  import { visible } from '../menu/layout';
  import { actions as shortcuts, bindingLabel } from '../actions/registry';
  let help = $state<HTMLDialogElement>();
  import { selected as skin } from '../settings/themes/theme';
  import { onMount, tick } from 'svelte';
  import { SvelteMap } from 'svelte/reactivity';
  import { BridgeFailure, type Client, type ClientUpdate } from '../bridge/client';
  import type { BookmarkDraft, Ratings, Site, Suggestions, Job, SearchPost } from '../bridge/types';
  import { actionLabel, settings } from '../actions/registry';
  import { isEditing, resolveKey, SoloAlt } from '../actions/keyboard';
  import Library from '../bookmarks/Library.svelte';
  import Add from '../bookmarks/Add.svelte';
  let bookmarkAccountRevision = $state(0);
  let library = $state(false),
    libraryQuery = $state(''),
    rules = $state(false);
  let adding = $state.raw<{ post: SearchPost; create: boolean; draft: BookmarkDraft }>();
  let preparing = false;
  let back: HTMLElement | null = null;
  let deferred = $state<Site>();
  async function bookmark(post: SearchPost, create = false) {
    if (library || downloads || adding || preparing) return;
    preparing = true;
    const context = currentTab;
    back = document.activeElement as HTMLElement;
    settingsIssue = '';
    try {
      const draft = await api.bookmarks({ op: 'bookmark_prepare', selection: post.selection });
      if (disposed || context !== currentTab || library || downloads) return;
      const matches = draft.suggested.filter((id) => draft.automatic.includes(id));
      if (create || !matches.length) {
        adding = { post, create, draft };
        return;
      }
      const saved = await api.bookmarks({
        op: 'bookmark_save',
        selection: post.selection,
        revision: draft.revision,
        folders: [...new Set([...draft.members, ...matches])],
        drafts: [],
      });
      if (saved.download_failed) settingsIssue = t('bmFailed');
    } catch (e) {
      if (!disposed && context === currentTab) settingsIssue = describe(e);
    } finally {
      preparing = false;
    }
  }
  function dismissAdd(message = '') {
    adding = undefined;
    settingsIssue = message;
    void tick().then(() => back?.isConnected && back.focus());
  }
  function toggleLibrary(showRules = false) {
    blacklist?.stop();
    menu = false;
    popup = undefined;
    blacklist?.close();
    if (library) {
      library = false;
      void api.bookmarks({ op: 'bookmark_release' }).catch(() => {});
      if (deferred) {
        const target = deferred;
        deferred = undefined;
        void configure(target, requestedFeed);
      }
    } else {
      void gallery?.remember().catch(() => {});
      sample = undefined;
      library = true;
      rules = showRules;
    }
  }
  import Blacklist from '../menu/Blacklist.svelte';
  let blacklist = $state<Blacklist>()!;
  let filtering = $state(false);
  let filterSerial = 0;
  let filterError = $state('');
  async function toggleRules() {
    const { token, shown } = view;
    if (!token) return;
    try {
      await gallery?.remember();
      await api.reveal(token, !shown);
    } catch (e) {
      settingsIssue = describe(e);
    }
  }
  async function refreshRules() {
    const ticket = ++filterSerial;
    const tab = currentTab;
    clearBatch();
    blacklist?.close();
    selected = undefined;
    sample = undefined;
    hiddenSelection = false;
    filtering = true;
    filterError = '';
    feed?.revoke();
    try {
      // Read one full snapshot after the current page settles, including its retry state.
      await feed?.settled();
      if (ticket !== filterSerial || disposed) return;
      const result = await api.filtered();
      if (ticket !== filterSerial || result.tab !== tab || tab !== currentTab || disposed) return;
      hiddenSelection = result.hidden_selection;
      selected = result.posts.find((p) => p.post.number === result.selected);
      position = { anchor: result.anchor, offset: result.offset };
      messages = new Map();
      failures = new Map();
      network = false;
      feed?.refilter(
        result.posts,
        !!result.after,
        result.hidden,
        result.shown,
        result.token,
        result.selection_scope,
      );
    } catch (e) {
      if (ticket === filterSerial && !disposed) {
        feed?.revoke();
        filterError = describe(e);
      }
    } finally {
      if (ticket === filterSerial) filtering = false;
    }
  }
  import Commands from '../menu/Commands.svelte';
  import { toggleFullscreen } from '../bridge/window';
  import { t } from '../text/catalog';
  import type { Entry, Resumed } from '../bridge/types';

  import Details from './Details.svelte';
  import { bridgeErrors } from '../text/bridge';
  import { describe, sites, text } from '../text/search';
  import { cardFailures, Feed, initial, type Snapshot } from './feed';
  import { available, selected as selectedRatings } from './tags';
  import { settingsText } from '../text/settings';
  import TagField from './TagField.svelte';
  import Gallery from '../gallery/Gallery.svelte';

  import { labels as dl } from '../text/downloads';

  import MediaLibrary from '../local-media/Library.svelte';
  let mediaDialog = $state<ReturnType<typeof MediaLibrary>>();
  let mediaOpen = $state(false);
  import Downloads from '../downloads/Downloads.svelte';
  import PostPanel from '../post/PostPanel.svelte';

  interface Props {
    jobs: Job[];
    api: Client;
    start: { site: Site; fresh: boolean; library?: boolean };
    listen: (handler: (event: ClientUpdate) => void) => () => void;
    preferences: import('../bridge/types').Preferences | undefined;
  }
  let { jobs, api, start, listen, preferences }: Props = $props();

  import TabBar from '../tabs/TabBar.svelte';
  import { Navigation, type Operation } from '../tabs/model';
  import { resolvePointer } from '../actions/pointer';
  const navigation = new Navigation();
  const drafts = new Map<string, string>();
  let entries = $state.raw<Entry[]>([]);
  let currentTab = $state('');
  let choicesRevision = $state(0);
  let gallery = $state<Gallery>();
  let transitioning = $state(false);
  let config = $derived(preferences?.personalization?.layout ?? {});
  let toolbar = $derived(visible(config, 'toolbar'));
  let keys = $derived(entries.map((x) => x.key));
  let popup = $state<{ key: string; x: number; y: number }>();
  function context(e: MouseEvent, key: string) {
    e.preventDefault();
    menu = false;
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
  let hiddenSelection = $state(false);
  function tagClick(tag: string, e: MouseEvent) {
    const action = resolvePointer(e, 'tags');
    if (action === 'tags.openBackground' || action === 'tags.openNow')
      command('new', currentTab, [tag], action === 'tags.openBackground');
    else if (action === 'tags.favorite' && selected) {
      const id = selected.selection;
      void api
        .favoriteTag(id, tag)
        .then(() => {
          if (selected?.selection === id) settingsIssue = t('savedTag');
        })
        .catch((e) => {
          if (selected?.selection === id) settingsIssue = describe(e);
        });
    } else if (action === 'tags.include' || action === 'tags.exclude')
      input = [input.trim(), (action === 'tags.exclude' ? '-' : '') + tag]
        .filter(Boolean)
        .join(' ');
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
        async function create(parent: Entry, site: Site) {
          const result = await api.draftTab(site, query);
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
              else if (op === 'close') await create(item, site);
              else return;
            }
            if (op === 'unload') await unload(source);
            else {
              const result = await api.dropTab(source);
              if (result.truncated) settingsIssue = t('largeTab');
              entries = entries.filter((x) => x.key !== source);
              navigation.forget(source);
              drafts.delete(source);
              batches.delete(source);
            }
            break;
          }
          case 'others':
            await activate(source);
            for (const k of keys) await unload(k);
            break;
          case 'duplicate': {
            const value = drafts.get(source) ?? item.tags.join(' ');
            const copy = await api.duplicateTab(source);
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
            await create(item, op === 'new' ? (item.site ?? site) : op);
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
    choicesRevision++;
    operation++;
    suggestionRequest++;
    warming = undefined;
    busy = false;
    currentTab = result.tab;
    for (const key of batches.keys()) {
      if (!entries.some((entry) => entry.key === key)) batches.delete(key);
    }
    const restoredBatch = batches.get(currentTab);
    if (restoredBatch?.scope !== result.selection_scope) clearBatch();
    else {
      const numbers = new Set(
        result.posts
          .filter((post) => restoredBatch.numbers.has(post.post.number))
          .map((post) => post.post.number),
      );
      if (numbers.size !== restoredBatch.numbers.size)
        batches.set(currentTab, { ...restoredBatch, numbers });
    }
    navigation.visit(currentTab);
    const item = entries.find((x) => x.key === currentTab)!;
    site = item.site ?? start.site;
    policy = result.ratings;
    opened = result.opened ? site : undefined;
    tags = item.tags;
    input = drafts.get(currentTab) ?? tags.join(' ');
    display = result.display;
    preferred = result.width ?? 0;
    hiddenSelection = result.hidden_selection;
    selected = result.posts.find((p) => p.post.number === result.selected);
    position = { anchor: result.anchor, offset: result.offset };
    sample = undefined;
    error = '';
    requestedFeed = hasSearch = result.opened;
    feed?.restore(
      result.posts,
      !!result.after,
      result.hidden,
      result.shown,
      result.token,
      result.selection_scope,
    );
    if (item.pending) search(tags);
  }
  async function initialize() {
    try {
      const result = await api.startupTabs();
      if (disposed) return;
      library = !!start.library;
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
  let display = $state<import('../bridge/types').DisplayOptions>({
    layout: 0,
    pinned: false,
    card_size: null,
    image_height: null,
    wrap_tags: false,
    image_collapsed: false,
    info_collapsed: false,
  });
  let preferred = $state(0);
  let space = $state(0);
  let quit: HTMLDialogElement;
  let quitError = $state('');
  let quitting = $state(false);
  let nav: HTMLButtonElement;
  const alt = new SoloAlt();
  let menu = $state(false);
  let commands = $state<Commands>();
  function execute(id: string) {
    menu = false;
    popup = undefined;
    if (id === 'shortcuts') help?.showModal();
    if (id === 'media') mediaOpen = true;
    if (id === 'library') toggleLibrary();
    if (id === 'selectAll') {
      const q = document.getElementById('query') as HTMLInputElement | null;
      q?.focus();
      q?.select();
    }
    if (id === 'fullscreen') void toggleFullscreen().catch((e) => (settingsIssue = describe(e)));
    if (id === 'downloads') showQueue(true);
    if (id === 'settings') void openSettings();
    if (id === 'search') document.getElementById('query')?.focus();
  }
  let previousFocus: HTMLElement | null = null;

  function choose(index?: number) {
    const target = index === undefined ? undefined : view.posts[index];
    if (target?.selection !== selected?.selection) sample = undefined;
    selected = target;
    hiddenSelection = false;
    if (settingsIssue === t('savedTag')) settingsIssue = '';
  }

  function closePanel() {
    display.pinned = false;
    choose();
  }
  function showQueue(show: boolean) {
    downloads = show;
    if (show) menu = false;
    sample = undefined;
    if (!show) void tick().then(() => nav.focus());
  }
  function keydown(event: KeyboardEvent) {
    alt.keydown(event);
    if (quit?.open || adding || document.querySelector('dialog[open]')) return;
    if (document.querySelector('.image-menu')) {
      const action = resolveKey(event, false, 'feed');
      if (action === 'post.bookmark' || action === 'post.download') {
        event.preventDefault();
        blacklist.shortcut(action === 'post.bookmark' ? 'bookmark' : 'download');
      }
      return;
    }
    if (!library && !downloads && !menu && !popup && !marking && selected && api) {
      const action = resolveKey(
        event,
        isEditing(event.target),
        'feed',
        feedActionAvailable(api.capabilities),
      );
      if (action === 'post.saveAs' || action === 'post.openPage' || action === 'feed.menu') {
        event.preventDefault();
        blacklist.invoke(selected, action);
        return;
      }
      if (action === 'post.download') {
        event.preventDefault();
        blacklist.download(selected);
        return;
      }
      if (
        action === 'feed.view' &&
        !(
          event.target instanceof Element &&
          event.target.closest('button,input,select,textarea,[role=separator]')
        )
      ) {
        event.preventDefault();
        void blacklist.open(selected.selection);
        return;
      }
    }
    if (library && !downloads) {
      if (event.key === 'Escape' && !isEditing(event.target) && !event.defaultPrevented)
        toggleLibrary();
      return;
    }
    if (
      marking &&
      !queueing &&
      !downloads &&
      !menu &&
      !popup &&
      event.key === 'Escape' &&
      !isEditing(event.target)
    ) {
      event.preventDefault();
      clearBatch();
      return;
    }
    if (
      !downloads &&
      !menu &&
      !popup &&
      !marking &&
      selected &&
      resolveKey(event, isEditing(event.target), 'feed') === 'post.bookmark'
    ) {
      event.preventDefault();
      bookmark(selected);
      return;
    }
    const action = resolveKey(event, isEditing(event.target));
    if (action === 'window.openSettings') {
      event.preventDefault();
      void openSettings();
      return;
    }
    if (action === 'menu.toggle' && !downloads) {
      event.preventDefault();
      void toggleMenu();
      return;
    }
    if (action?.startsWith('tab.') && !downloads) {
      event.preventDefault();
      command(action.slice(4) as Operation);
      return;
    }
    if (menu || popup) {
      if (event.key === 'Escape') event.preventDefault();
      return;
    }
    if (resolveKey(event, isEditing(event.target), 'panel') !== 'panel.dismiss') return;
    if (!downloads && !selected && !hiddenSelection && !display.pinned) return;
    event.preventDefault();
    if (downloads) showQueue(false);
    else closePanel();
  }

  async function keyup(event: KeyboardEvent) {
    if (!event.ctrlKey && !event.altKey && !event.shiftKey && !event.metaKey)
      void chain.then(() => navigation.end());
    if (
      alt.keyup(
        event,
        isEditing(event.target),
        library || !!adding || downloads || mediaOpen || quit?.open,
      ) !== 'menu.toggle'
    )
      return;
    event.preventDefault();
    await toggleMenu();
  }
  async function toggleMenu() {
    if (menu) {
      menu = false;
      previousFocus?.focus();
    } else {
      previousFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      popup = undefined;
      menu = true;
      await tick();
      commands?.focus();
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
  type Batch = { scope: string; numbers: ReadonlySet<string> };
  const batches = new SvelteMap<string, Batch>();
  const batch = $derived(batches.get(currentTab));
  const marking = $derived(batch?.scope === view.selectionScope ? batch?.numbers : undefined);
  let queueing = $state(false);
  let batchStatus = $state('');
  let batchError = $state('');

  function clearBatch() {
    batches.delete(currentTab);
    batchStatus = '';
    batchError = '';
  }

  function startBatch() {
    if (!view.selectionScope) return;
    clearBatch();
    batches.set(currentTab, { scope: view.selectionScope, numbers: new Set() });
  }

  function mark(number: string) {
    if (!marking || !batch || queueing) return;
    const numbers = new Set(marking);
    if (!numbers.delete(number)) numbers.add(number);
    batches.set(currentTab, { ...batch, numbers });
  }

  function selectLoaded() {
    if (!batch) return;
    batches.set(currentTab, { ...batch, numbers: new Set(view.posts.map((p) => p.post.number)) });
  }

  async function queueBatch(chooseFolder = false) {
    const tab = currentTab;
    const { token, posts } = view;
    const draft = batch;
    if (!draft || !marking?.size || !token || queueing) return;
    const chosen = posts.filter((post) => draft.numbers.has(post.post.number));
    if (!chosen.length) return;
    queueing = true;
    batchStatus = '';
    batchError = '';
    try {
      const result = await api.enqueueBatch(
        token,
        chosen.map((post) => post.selection),
        chooseFolder,
      );
      if (!result || batches.get(tab) !== draft) return;
      const unavailable = new Set(result.unavailable);
      batches.set(tab, {
        ...draft,
        numbers: new Set(
          chosen.filter((post) => unavailable.has(post.selection)).map((post) => post.post.number),
        ),
      });
      if (currentTab === tab)
        batchStatus = t('bulkOutcome', {
          added: result.added,
          active: result.active,
          unavailable: unavailable.size,
        });
    } catch (reason) {
      if (currentTab === tab && batches.get(tab) === draft) batchError = describe(reason);
    } finally {
      queueing = false;
    }
  }

  let messages = $state.raw(new Map<string, string>());
  let failures = $state.raw(new Map<string, import('../bridge/types').BridgeError>());
  let common = $derived([...failures].filter(([, e]) => e.code === 'transport'));
  let network = $state(false);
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
    clearBatch();
    filterSerial++;
    filtering = false;
    filterError = '';
    position = undefined;
    hasSearch = true;
    requestedFeed = true;
    choose();
    tags = query;
    entries = entries.map((x) => (x.key === currentTab ? { ...x, site, tags: query } : x));
    messages = new Map();
    failures = new Map();
    network = false;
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
    if (!prefix || preferences?.suggestions === false) return;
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
      if (event.kind === 'viewer_action') {
        if (event.selection.startsWith('local:')) {
          mediaDialog?.native(event.selection, event.action);
          return;
        }
        void blacklist
          .native(event.selection, event.action, event.detached, event.revision)
          .catch((e) => (settingsIssue = describe(e)));
        return;
      }
      if (adding && (event.kind === 'filtered' || event.kind === 'reset')) dismissAdd();
      if (event.kind === 'filtered') {
        void refreshRules();
        return;
      }
      if (event.kind === 'save_failed') {
        settingsIssue = t('saveFailed');
        quitting = false;
        quit.close();
      } else if (event.kind === 'sample') {
        if (!downloads && !library && event.selection === selected?.selection) {
          sample = event.pending ? undefined : event.uri;
        }
      } else if (event.kind === 'confirm_quit') {
        if (!quit.open) quit.showModal();
      } else if (event.kind === 'switch_site') {
        if (library) deferred = event.site;
        else if (site !== event.site || !opened) void configure(event.site, requestedFeed);
      } else if (event.kind === 'account_saved') {
        bookmarkAccountRevision++;
        if (library && site === 'gelbooru') deferred = site;
        else if (site === 'gelbooru') void configure(site, requestedFeed);
      } else if (event.kind === 'reset') {
        if (!event.switchingTab) clearBatch();
        batchStatus = '';
        batchError = '';
        choicesRevision++;
        filterSerial++;
        filtering = false;
        filterError = '';
        if (event.ratings !== undefined) policy = event.ratings;
        choose();
        feed?.reset();
        suggestions = undefined;
        network = false;
        messages = new Map();
        failures = new Map();
        network = false;
        cacheWarning = false;
        if (event.refresh && opened && !busy && hasSearch) {
          if (library) {
            deferred = site;
            return;
          }
          const version = operation;
          void tick().then(() => {
            if (version === operation && !disposed) runSearch(tags);
          });
        }
      } else if (event.kind === 'suggestions') suggestions = event.state;
      else if (event.kind === 'thumbnails') {
        ({ messages, network, failures } = cardFailures(event.cards));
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
<dialog bind:this={help}>
  <button onclick={() => help?.close()}>{t('ruleClose')}</button>
  {#each shortcuts as item}<p>
      {actionLabel(item)} · {item.context} <kbd>{bindingLabel(item)}</kbd>
    </p>{/each}
</dialog>
<main class="search" class:covered={downloads} inert={downloads || transitioning || !currentTab}>
  <header>
    {#if (menu || popup) && !downloads}
      <Commands
        {config}
        bind:this={commands}
        {command}
        multiple={entries.length > 1}
        {popup}
        run={execute}
        layout={display.layout}
        changeLayout={(n) => {
          display.layout = n;
          menu = false;
        }}
        close={() => (popup = undefined)}
      />
    {/if}
    {#if !library && entries.length > 1}<TabBar
        {entries}
        current={currentTab}
        {context}
        {command}
        {move}
      />{/if}
    <div
      class="toolbar"
      style:grid-template-columns={[
        ...toolbar.map((id) => (id === 'search' ? 'minmax(0,1fr)' : 'auto')),
        toolbar.includes('search') ? 'auto' : '1fr',
      ].join(' ')}
    >
      {#each [...toolbar, ...['hidden', 'search'].filter((id) => !toolbar.includes(id))] as part (part)}
        {#if part === 'settings'}
          <div class="site">
            <button
              class="settings"
              oncontextmenu={(e) => context(e, currentTab)}
              aria-label={actionLabel(settings)}
              onclick={openSettings}
            >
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
            </button>
            <select
              class="provider"
              aria-label={t('search.provider')}
              value={site}
              disabled={busy || !!adding}
              onchange={(e) => {
                const target = e.currentTarget.value as Site;
                deferred = undefined;
                if (library) toggleLibrary();
                if (downloads) showQueue(false);
                void configure(target, true);
              }}
            >
              {#each Object.entries(sites) as [id, label]}
                <option value={id}>{label}</option>
              {/each}
            </select>
          </div>
          {#if settingsIssue}<span class="settings-issue" role="alert">{settingsIssue}</span>{/if}
        {:else if part === 'hidden'}
          <Blacklist
            hideCount={!toolbar.includes('hidden')}
            bind:this={blacklist}
            selected={selected?.selection}
            blocked={library || downloads || !!adding || filtering || hiddenSelection}
            preview={choose}
            search={(name) => command('new', currentTab, [name])}
            {bookmark}
            rules={() => toggleLibrary(true)}
            {jobs}
            {preferences}
            {api}
            {view}
            toggle={toggleRules}
            report={(message) => (settingsIssue = message)}
          />
        {:else if part === 'media'}
          <button
            class="books media-button"
            aria-label={t('media.title')}
            title={t('media.title')}
            onclick={() => (mediaOpen = true)}
          >
            <svg
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.7"
              aria-hidden="true"
            >
              <rect x="3" y="4" width="18" height="16" rx="2" />
              <circle cx="9" cy="9" r="1.5" />
              <path d="m3 17 5-4 3 2 5-5 5 5" />
            </svg><span>{t('media.title')}</span>
          </button>
        {:else if part === 'library'}<button
            class="books"
            aria-pressed={library}
            title={library ? t('bmReturn') : t('settings.startup.bookmarks')}
            onclick={() => toggleLibrary()}
          >
            <svg
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.7"
              aria-hidden="true"
            >
              <path d="M5 3h14v18l-7-5-7 5Z" />
            </svg>{t('settings.startup.bookmarks')}
          </button>
        {:else}<div class="query-wrap" hidden={!toolbar.includes('search')}>
            {#if library}<input
                type="search"
                class="local"
                bind:value={libraryQuery}
                placeholder={t('bmSearch')}
                aria-label={t('bmSearch')}
              />{:else}
              {#key currentTab}<TagField
                  choices={api.searchChoices}
                  {choicesRevision}
                  bind:value={input}
                  disabled={transitioning || !currentTab || busy || !!error}
                  suggestions={preferences?.suggestions === false ? undefined : suggestions}
                  {suggest}
                  submit={search}
                />{/key}{/if}
          </div>{/if}{/each}<button
        class="download-nav"
        aria-label={dl.downloads}
        title={dl.downloads}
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
      </button>
    </div>
    {#if network && view.phase !== 'failed' && common[0]}<div role="alert">
        {bridgeErrors.transport}
        <button
          onclick={() => {
            for (const [id] of common) void api.retryThumbnail(id).catch(() => {});
          }}
        >
          {text.retry}
        </button>
        <Details error={common[0][1]} source="media" />
      </div>{/if}
    {#if cacheWarning}<div role="alert">{text.cache}</div>{/if}
  </header>
  {#if library && currentTab}<Library
      {api}
      query={libraryQuery}
      revision={JSON.stringify([preferences?.revision, bookmarkAccountRevision])}
      {rules}
    />{/if}
  <div class="workspace" class:covered={library} inert={library} bind:clientWidth={space}>
    <section>
      {#if error}
        <div class="notice" role="alert">
          {error}
          <button onclick={credentialsRequired ? openSettings : retry}>
            {credentialsRequired ? settingsText.accountRequired : text.retry}
          </button>
        </div>
      {:else if filterError}
        <div class="notice" role="alert">
          {filterError}<button onclick={refreshRules}>{text.retry}</button>
        </div>
      {:else if filtering}<div class="notice">{text.loading}</div>
      {:else if hasSearch && feed}
        <div class="batch-toolbar">
          {#if marking}
            <button disabled={queueing} onclick={clearBatch}>{t('bmDoneSelecting')}</button>
            <button disabled={queueing || !view.posts.length} onclick={selectLoaded}>
              {t('feedSelectLoaded')}
            </button>
            <span>{t('bmCount', { count: marking.size })}</span>
            <button disabled={queueing || !marking.size} onclick={() => queueBatch()}>
              {t('bulkDownload')}
            </button>
            <button disabled={queueing || !marking.size} onclick={() => queueBatch(true)}>
              {t('bulkSaveAs')}
            </button>
            {#if queueing || batchStatus}
              <span role="status">{queueing ? t('bulkQueueing') : batchStatus}</span>
            {/if}
            {#if batchError}<span role="alert">{batchError}</span>{/if}
          {:else}
            <button disabled={queueing || !view.posts.length} onclick={startBatch}>
              {t('feedSelect')}
            </button>
          {/if}
        </div>
        {#key view.generation}
          <Gallery
            gap={skin(preferences)?.gap}
            bind:this={gallery}
            openViewer={(key) => blacklist.open(key)}
            why={(e, key) => blacklist.context(e, key)}
            initialPosition={position}
            {preferred}
            bind:display
            {api}
            {feed}
            {view}
            {marking}
            {mark}
            {messages}
            {failures}
            focus={selected?.selection}
            {hiddenSelection}
            {choose}
            paused={downloads || library}
            empty={choices.some((r) => selectedRatings(policy).includes(r))
              ? text.empty
              : text.none}
          />
        {/key}
      {:else if busy}<div class="notice">{text.loading}</div>{/if}
    </section>
    {#if api && (selected || hiddenSelection || display.pinned)}
      <PostPanel
        play={(key) => blacklist.play(key)}
        openViewer={(key) => blacklist.open(key)}
        context={(e, key) => blacklist.context(e, key)}
        {preferences}
        {bookmark}
        {tagClick}
        bind:display
        hidden={hiddenSelection}
        {api}
        post={selected}
        {jobs}
        {space}
        bind:preferred
        message={selected ? messages.get(selected.selection) : undefined}
        sample={downloads ? undefined : sample}
        close={closePanel}
      />
    {/if}
  </div>
</main>
{#if adding}<Add
    {api}
    post={adding.post}
    create={adding.create}
    initial={adding.draft}
    close={dismissAdd}
  />{/if}
{#if mediaOpen && api}
  {#key preferences?.revision}
    <MediaLibrary
      bind:this={mediaDialog}
      permanent={!!preferences?.playback.controls}
      {api}
      close={() => {
        mediaOpen = false;
        if (!downloads) nav.focus();
      }}
    />
  {/key}
{/if}
{#if downloads && api}
  <Downloads
    {api}
    {jobs}
    downloadFolder={preferences?.download_folder}
    showMedia={() => (mediaOpen = true)}
    back={() => showQueue(false)}
  />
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
  .covered {
    visibility: hidden;
  }
  .books {
    display: flex;
    gap: 0.45rem;
    align-items: center;
  }
  .books svg {
    width: var(--icon-size);
  }
  .books[aria-pressed='true'] {
    color: var(--accent);
  }
  .local {
    background: var(--surface-active);
    color: var(--text);
    border: 1px solid var(--border);
    min-width: 0;
    padding: 0.5rem;
  }
  .workspace {
    grid-area: 2/1;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    grid-template-rows: minmax(0, 1fr);
  }
  .query-wrap {
    min-width: 0;
  }
  .query-wrap:not([hidden]) {
    display: grid;
  }
  @media (max-width: 62rem) {
    .media-button span {
      display: none;
    }
  }
  .toolbar {
    display: grid;
    grid-template-columns: auto auto auto minmax(0, 1fr) auto;
    align-items: center;
    gap: var(--space-2);
    background: var(--surface);
    min-height: var(--toolbar-height);
    padding: 0 var(--space-2);
    position: relative;
  }
  .toolbar .download-nav {
    display: flex;
    align-items: center;
  }
  .download-nav svg {
    width: var(--icon-size);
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
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: auto minmax(0, 1fr);
  }
  header {
    min-width: 0;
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
    position: absolute;
    top: 100%;
    left: 0;
    z-index: 5;
    background: var(--surface);
    padding: var(--space-2);
    color: var(--error);
  }
  .site > .provider {
    color: var(--muted);
  }
  .search :global(input[type='text']),
  .search :global(button:where(:not([role='menuitem']))),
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
  .search :global(button:where(:not([role='menuitem']))),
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
  section {
    min-height: 0;
    padding: 6px 6px 0;
    display: flex;
    flex-direction: column;
  }
  .batch-toolbar {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-2);
    padding-block-end: var(--space-1);
  }
  .notice {
    height: 100%;
    display: flex;
    gap: 12px;
    align-items: center;
    justify-content: center;
  }
</style>
