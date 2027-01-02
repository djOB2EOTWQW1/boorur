import { viewerText } from '../menu/image';
import { Channel, invoke } from '@tauri-apps/api/core';
import { availabilityReason, bridgeErrors } from '../text/bridge';
import { PreviewBindings } from './previews';
import type {
  Availability,
  BridgeError,
  Connection,
  RuleEdit,
  Scope,
  Command,
  Context,
  DisplayOptions,
  Op,
  PreferenceEdit,
  Ratings,
  Reply,
  Site,
  Update,
  WireUpdate,
  WindowEvent,
} from './types';

export class BridgeFailure extends Error {
  constructor(readonly detail: BridgeError) {
    super(
      detail.code === 'command_unavailable'
        ? (availabilityReason(detail.reason) ?? bridgeErrors.command_unavailable)
        : bridgeErrors[detail.code],
    );
  }
}

function failure(raw: unknown) {
  if (
    typeof raw === 'object' &&
    raw &&
    'code' in raw &&
    typeof raw.code === 'string' &&
    Object.hasOwn(bridgeErrors, raw.code)
  ) {
    return new BridgeFailure(raw as BridgeError);
  }
  return new BridgeFailure({ code: 'unavailable' });
}

function requireAvailable<T>(status: Availability, call: () => Promise<T>): Promise<T> {
  if (status === 'available') return call();
  return Promise.reject(new BridgeFailure({ code: 'command_unavailable', reason: status }));
}

const stale = () => new BridgeFailure({ code: 'stale' });

export type ClientUpdate =
  Update | { kind: 'reset'; ratings?: Ratings; refresh?: true; switchingTab?: true };

// Serialize short mutations in call order. Searches and downloads only wait
// for prior mutations, so an in-flight HTTP request never blocks the controls.
export async function connect(onUpdate: (event: ClientUpdate) => void) {
  const previews = new PreviewBindings();
  let context = '';
  let continuation = 0;
  let searches = 0,
    suggestions = 0,
    viewport = 0;
  let focused: string | undefined;
  let focusRevision = 0;
  let closed = false;
  let pending = Promise.resolve();

  let invalidations = 0;
  let switching = 0;
  const events = new Channel<WireUpdate>();
  events.onmessage = (event) => {
    if (closed) return;
    if (event.kind === 'disconnected') {
      closed = true;
      clear();
      return;
    }
    if (event.kind === 'filtered') {
      if (context !== event.context) return;
      ++viewport;
      focused = undefined;
      previews.update([]);
      onUpdate(event);
      return;
    }
    if (event.kind === 'invalidated') {
      if (context && /^\d+$/.test(context) && BigInt(event.context) <= BigInt(context)) return;
      ++invalidations;
      context = event.context;
      clear(event.ratings, event.refresh);
      return;
    }
    if (
      (event.kind === 'sample' || event.kind === 'suggestions' || event.kind === 'thumbnails') &&
      event.context !== context
    )
      return;
    if (
      event.kind === 'sample' &&
      (event.selection !== focused || event.revision !== focusRevision)
    )
      return;
    if (event.kind === 'suggestions' && event.revision !== suggestions) return;
    if (event.kind === 'thumbnails') {
      if (event.revision !== viewport) return;
      previews.update(event.cards);
    }
    onUpdate(event);
  };
  const {
    client,
    context: initial,
    capabilities,
  } = await invoke<Connection>('bridge_connect', {
    events,
  }).catch((e) => {
    throw failure(e);
  });
  if (!invalidations) context = initial;
  function send<K extends Op>(command: Command<K>): Promise<Reply<K>> {
    const version = invalidations;
    return invoke<Reply<K>>('bridge_call', { client, context, command }).then(
      (result) => {
        const global =
          command.op === 'preferences' ||
          command.op === 'edit_preferences' ||
          command.op === 'open_settings';
        if (command.op !== 'disconnect' && (closed || (!global && version !== invalidations)))
          throw stale();
        return result;
      },
      (e) => {
        throw failure(e);
      },
    );
  }

  function order<T>(action: () => Promise<T>) {
    if (closed) return Promise.reject(stale());
    const version = invalidations;
    const result = pending.then(() => {
      if (closed || version !== invalidations) throw stale();
      return action();
    });
    pending = result.then(
      () => {},
      () => {},
    );
    return result;
  }

  function clear(ratings?: Ratings, refresh?: boolean, switchingTab?: true) {
    continuation = 0;
    ++searches;
    ++suggestions;
    ++viewport;
    focused = undefined;
    previews.update([]);
    onUpdate({
      kind: 'reset',
      ...(ratings === undefined ? {} : { ratings }),
      ...(refresh ? { refresh: true as const } : {}),
      ...(switchingTab ? { switchingTab } : {}),
    });
  }

  function change(command: Command<'choose_site' | 'open' | 'set_ratings' | 'close'>) {
    if (switching) return Promise.reject(stale());
    clear();
    return order(async () => {
      const result: Context = await send(command);
      context = result.context;
      return result.ratings;
    });
  }

  function restore(
    command: Command<
      'startup_tabs' | 'duplicate_tab' | 'reopen_tab' | 'resume' | 'new_tab' | 'activate'
    >,
  ) {
    ++switching;
    clear(undefined, undefined, true);
    return order(async () => {
      const result = await send(command);
      context = result.context;
      searches = Math.max(searches, result.revision);
      continuation = result.after ?? 0;
      return result;
    }).finally(() => {
      --switching;
    });
  }

  return {
    capabilities,
    localMedia: <K extends Extract<Op, `local_media_${string}`>>(command: Command<K>) =>
      command.op === 'local_media_view' || command.op === 'local_media_remove'
        ? order(() => send<K>(command))
        : send<K>(command),
    bookmarks: <K extends Extract<Op, `bookmark_${string}`>>(command: Command<K>) =>
      command.op === 'bookmark_inspect' ||
      command.op === 'bookmark_list' ||
      command.op === 'bookmark_release'
        ? order(() => send<K>(command))
        : send<K>(command),
    filtered: () =>
      order(async () => {
        const version = searches;
        const result = await send({ op: 'resume' });
        if (result.context !== context || version !== searches || switching) throw stale();
        continuation = result.after ?? 0;
        return result;
      }),
    reveal: (token: string, shown: boolean) => order(() => send({ op: 'reveal', token, shown })),
    why: (selection: string) => order(() => send({ op: 'why', selection })),
    locateRule: (selection: string, id: string) =>
      order(() => send({ op: 'locate_rule', selection, id })),
    startupTabs: () => restore({ op: 'startup_tabs' }),
    duplicateTab: (tab: string) => restore({ op: 'duplicate_tab', tab }),
    reopenTab: () => restore({ op: 'reopen_tab' }),
    draftTab: (site: Site, tags: string[], isPrivate: boolean) =>
      order(() => send({ op: 'draft_tab', site, tags, private: isPrivate })),
    reorder: (keys: string[]) => order(() => send({ op: 'reorder', keys })),
    searchChoices: () => order(() => send({ op: 'search_choices', context })),
    favoriteTag: (selection: string, tag: string) =>
      order(() => send({ op: 'favorite_tag', selection, tag })),
    remember: (anchor: string | null, offset: number, width: number, display?: DisplayOptions) =>
      order(() =>
        send({
          op: 'remember',
          display,
          anchor,
          offset: Math.round(offset),
          width: Math.round(width),
        }),
      ),
    sweep: () => order(() => send({ op: 'sweep' })),
    resume: () => restore({ op: 'resume' }),
    newTab: (isPrivate = false) => restore({ op: 'new_tab', private: isPrivate }),
    activate: (tab: string) => restore({ op: 'activate', tab }),
    unload: (tab: string) => order(() => send({ op: 'unload', tab })),
    dropTab: (tab: string) => order(() => send({ op: 'drop_tab', tab })),
    viewer: (
      selection: string,
      detached: boolean,
      menu: import('../menu/image').MenuItem[],
      revision: number,
      original = false,
    ) =>
      order(() =>
        requireAvailable(detached ? capabilities.detached_viewer : capabilities.viewer, () =>
          send({
            op: 'viewer',
            selection,
            detached,
            menu: { revision, items: menu, text: viewerText() },
            original,
          }),
        ),
      ),
    playback: (
      selection: string,
      revision: number,
      bounds: import('../video/state').Bounds,
      items: import('../menu/image').MenuItem[],
      original: boolean,
    ) =>
      order(() =>
        requireAvailable(capabilities.inline_playback, () =>
          send({
            op: 'playback_open',
            selection,
            original,
            bounds,
            menu: { revision, items, text: viewerText() },
          }),
        ),
      ),
    playbackBounds: (
      selection: string,
      revision: number,
      bounds: import('../video/state').Bounds,
    ) =>
      order(() =>
        requireAvailable(capabilities.inline_playback, () =>
          send({ op: 'playback_bounds', selection, revision, bounds }),
        ),
      ),
    playbackClose: (selection: string, revision: number) =>
      order(() =>
        requireAvailable(capabilities.inline_playback, () =>
          send({ op: 'playback_close', selection, revision }),
        ),
      ),
    closeViewer: () =>
      order(() => requireAvailable(capabilities.viewer, () => send({ op: 'close_viewer' }))),
    copyPost: (selection: string, field: 'id' | 'page' | 'image' | 'tags') =>
      requireAvailable(capabilities.copy_post, () => send({ op: 'copy_post', selection, field })),
    grantView: (selection: string) => order(() => send({ op: 'grant_view', selection })),
    bindPreview: previews.bind.bind(previews),
    chooseSite: (site: Site) => change({ op: 'choose_site', site }),
    open: (site: Site) => change({ op: 'open', site }),
    preferences: () => order(async () => (await send({ op: 'preferences' })).preferences),
    editPreferences: (revision: string, edit: PreferenceEdit) =>
      order(async () => (await send({ op: 'edit_preferences', revision, edit })).preferences),
    pickPreferenceFolder: () =>
      order(async () => (await send({ op: 'pick_preference_folder' })).choice),
    openSettings: () => order(() => send({ op: 'open_settings' })),
    close: () => change({ op: 'close' }),
    setRatings: (ratings: Ratings) => change({ op: 'set_ratings', ratings }),
    ratings: () => order(async () => (await send({ op: 'ratings' })).ratings),
    suggest(prefix: string, limit?: number) {
      if (switching) return Promise.reject(stale());
      const revision = ++suggestions;
      return order(() => send({ op: 'suggest', prefix, limit, revision }));
    },
    async search(tags: string[], page: number, size: number, recordHistory = false) {
      if (switching) throw stale();
      continuation = 0;
      const revision = ++searches;
      await pending;
      if (closed || revision !== searches) throw stale();
      ++viewport;
      focused = undefined;
      previews.update([]);
      const result = await send({
        op: 'search',
        context,
        revision,
        tags,
        page,
        size,
        ...(recordHistory ? { record_history: true } : {}),
      }).catch((error) => {
        if (revision !== searches) throw stale();
        throw error;
      });
      if (revision !== searches) throw stale();
      continuation = result.has_next ? revision : 0;
      return result;
    },
    async loadMore() {
      if (!continuation || closed) throw stale();
      const after = continuation;
      if (switching) throw stale();
      continuation = 0;
      const revision = ++searches;
      await pending;
      if (closed || revision !== searches) throw stale();
      try {
        const result = await send({ op: 'load_more', context, revision, after });
        if (revision !== searches) throw stale();
        continuation = result.has_next ? revision : 0;
        return result;
      } catch (error) {
        if (revision !== searches) throw stale();
        continuation = after;
        throw error;
      }
    },
    panelPreviewDecoded: (uri: string, success: boolean) =>
      order(() => send({ op: 'panel_preview_decoded', uri, success })),
    retryThumbnail: (selection: string) => order(() => send({ op: 'retry_thumbnail', selection })),
    visible(selections: string[], focus?: string, retain_hidden = false) {
      const revision = ++viewport;
      if (focused !== focus) {
        focused = focus;
        focusRevision = revision;
      }
      previews.retain(new Set(selections));
      return order(() =>
        send({
          op: 'visible',
          revision,
          selections,
          focus,
          ...(retain_hidden ? { retain_hidden } : {}),
        }),
      );
    },
    async saveAs(selection: string, permanent: boolean) {
      await pending;
      if (closed) throw stale();
      return send({ op: 'save_as', selection, permanent });
    },
    previewDownload: (selection: string) => send({ op: 'download_preview', selection }),
    openSaved: (job_id: string) =>
      requireAvailable(capabilities.open_saved, () => send({ op: 'open_saved', job_id })),
    openPost: (selection: string) =>
      requireAvailable(capabilities.open_link, () => send({ op: 'open_post', selection })),
    enqueue: (selection: string) => order(() => send({ op: 'enqueue', selection })),
    async enqueueBatch(token: string, selections: string[], choose_folder: boolean) {
      const command = { op: 'enqueue_batch', token, selections, choose_folder } as const;
      if (!choose_folder) return order(() => send(command));
      await pending;
      if (closed || switching) throw stale();
      return send(command);
    },
    keepRunning: () => order(() => send({ op: 'keep_running' })),
    cancelAndQuit: () => order(() => send({ op: 'cancel_and_quit' })),
    jobs: () => order(async () => (await send({ op: 'jobs' })).jobs),
    cancel: (job_id: string) => order(() => send({ op: 'cancel', job_id })),
    retry: (job_id: string) => order(() => send({ op: 'retry', job_id })),
    async disconnect() {
      if (closed) return;
      closed = true;
      clear();
      await pending;
      await send({ op: 'disconnect' });
    },
  };
}

export type Client = Awaited<ReturnType<typeof connect>>;

async function auxiliary(onEvent: (event: WindowEvent) => void) {
  const events = new Channel<WindowEvent>();
  let closed = false;
  let pending = Promise.resolve();
  let revoked = 0n;
  events.onmessage = (event) => {
    if (closed) return;
    if (event.kind === 'disconnected') closed = true;
    else if (event.kind === 'revoked') revoked = BigInt(event.grant);
    onEvent(event);
  };
  const { client, capabilities } = await invoke<Connection>('bridge_connect', { events }).catch(
    (e) => {
      throw failure(e);
    },
  );
  function call<
    K extends
      | 'template_preview'
      | 'rules'
      | 'rule_target'
      | 'edit_rules'
      | 'transfer_style'
      | 'import_rules'
      | 'export_rules'
      | 'view'
      | 'policy'
      | 'change_policy'
      | 'disconnect'
      | 'preferences'
      | 'edit_preferences'
      | 'pick_preference_folder'
      | 'clear_history'
      | 'service'
      | 'switch_site'
      | 'save_gelbooru',
  >(command: Command<K>) {
    const result = pending.then(async () => {
      if (closed) throw stale();
      const reply = await invoke<Reply<K>>('bridge_call', { client, context: '', command }).catch(
        (e) => {
          throw failure(e);
        },
      );
      if (command.op === 'disconnect') closed = true;
      else if (closed || (reply && 'grant' in reply && BigInt(reply.grant) <= revoked))
        throw stale();
      return reply;
    });
    pending = result.then(
      () => {},
      () => {},
    );
    return result;
  }
  return { call, capabilities, disconnect: () => call({ op: 'disconnect' }) };
}

export async function connectSettings(onEvent: (event: WindowEvent) => void) {
  const { call, capabilities, disconnect } = await auxiliary(onEvent);
  return {
    capabilities,
    templatePreview: (folders: string[], filename: string) =>
      call({ op: 'template_preview', folders, filename }),
    rules: () => call({ op: 'rules' }),
    ruleTarget: () => call({ op: 'rule_target' }),
    editRules: (revision: string, edit: RuleEdit) => call({ op: 'edit_rules', revision, edit }),
    transfer: (theme: boolean, document: string | null) =>
      call({ op: 'transfer_style', theme, document }),
    importRules: () => call({ op: 'import_rules' }),
    exportRules: (scope: Scope, revision: string) => call({ op: 'export_rules', scope, revision }),
    preferences: async () => (await call({ op: 'preferences' })).preferences,
    editPreferences: async (revision: string, edit: PreferenceEdit) =>
      (await call({ op: 'edit_preferences', revision, edit })).preferences,
    pickPreferenceFolder: async () => (await call({ op: 'pick_preference_folder' })).choice,
    service: ((action: import('./service').ServiceAction) => {
      const status =
        action.kind === 'open_folder'
          ? capabilities.open_folder
          : action.kind === 'github' || action.kind === 'issue'
            ? capabilities.open_link
            : 'available';
      return requireAvailable(status, () => call({ op: 'service', action }));
    }) as import('./service').Service,
    clearHistory: () => call({ op: 'clear_history' }),
    switchSite: (site: Site) => call({ op: 'switch_site', site }),
    saveGelbooru: (user_id: string, api_key: string) =>
      call({ op: 'save_gelbooru', user_id, api_key }),
    policy: (site: Site) => call({ op: 'policy', site }),
    changePolicy: (site: Site, revision: string, ratings: Ratings) =>
      call({ op: 'change_policy', site, revision, ratings }),
    disconnect,
  };
}
export async function connectViewer(onEvent: (event: WindowEvent) => void) {
  const { call, disconnect } = await auxiliary(onEvent);
  return { view: () => call({ op: 'view' }), disconnect };
}
