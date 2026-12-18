import { Channel, invoke } from '@tauri-apps/api/core';
import { bridgeErrors } from '../text/bridge';
import { PreviewBindings } from './previews';
import type { BridgeError, Command, Context, Op, Ratings, Reply, Site, Update } from './types';

export class BridgeFailure extends Error {
  constructor(readonly detail: BridgeError) {
    super(bridgeErrors[detail.code]);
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

const stale = () => new BridgeFailure({ code: 'stale' });

// Serialize short mutations in call order. Searches and downloads only wait
// for prior mutations, so an in-flight HTTP request never blocks the controls.
export async function connect(onUpdate: (event: Update | { kind: 'reset' }) => void) {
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

  const events = new Channel<Update>();
  events.onmessage = (event) => {
    if (closed) return;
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
  const client = await invoke<string>('bridge_connect', { events }).catch((e) => {
    throw failure(e);
  });
  function send<K extends Op>(command: Command<K>): Promise<Reply<K>> {
    return invoke<Reply<K>>('bridge_call', { client, command }).catch((e) => {
      throw failure(e);
    });
  }

  function order<T>(action: () => Promise<T>) {
    if (closed) return Promise.reject(stale());
    const result = pending.then(action);
    pending = result.then(
      () => {},
      () => {},
    );
    return result;
  }

  function clear() {
    continuation = 0;
    ++searches;
    ++suggestions;
    ++viewport;
    focused = undefined;
    previews.update([]);
    onUpdate({ kind: 'reset' });
  }

  function change(command: Command<'open' | 'set_ratings' | 'close'>) {
    clear();
    return order(async () => {
      const result: Context = await send(command);
      context = result.context;
      return result.ratings;
    });
  }

  return {
    bindPreview: previews.bind.bind(previews),
    open: (site: Site) => change({ op: 'open', site }),
    saveGelbooru: (user_id: string, api_key: string) =>
      order(() => send({ op: 'save_gelbooru', user_id, api_key })),
    close: () => change({ op: 'close' }),
    setRatings: (ratings: Ratings) => change({ op: 'set_ratings', ratings }),
    ratings: () => order(async () => (await send({ op: 'ratings' })).ratings),
    suggest(prefix: string, limit?: number) {
      const revision = ++suggestions;
      return order(() => send({ op: 'suggest', prefix, limit, revision }));
    },
    async search(tags: string[], page: number, size: number) {
      continuation = 0;
      const revision = ++searches;
      await pending;
      if (closed || revision !== searches) throw stale();
      const result = await send({ op: 'search', context, revision, tags, page, size }).catch(
        (error) => {
          if (revision !== searches) throw stale();
          throw error;
        },
      );
      if (revision !== searches) throw stale();
      continuation = result.has_next ? revision : 0;
      ++viewport;
      focused = undefined;
      previews.update([]);
      return result;
    },
    async loadMore() {
      if (!continuation || closed) throw stale();
      const after = continuation;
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
    visible(selections: string[], focus?: string) {
      const revision = ++viewport;
      if (focused !== focus) {
        focused = focus;
        focusRevision = revision;
      }
      previews.retain(new Set(selections));
      return order(() => send({ op: 'visible', revision, selections, focus }));
    },
    async download(selection: string) {
      await pending;
      if (closed) throw stale();
      return send({ op: 'download', selection });
    },
    enqueue: (selection: string) => order(() => send({ op: 'enqueue', selection })),
    folder: () => order(() => send({ op: 'folder' })),
    selectFolder: () => order(() => send({ op: 'select_folder' })),
    defaultFolder: () => order(() => send({ op: 'default_folder' })),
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
