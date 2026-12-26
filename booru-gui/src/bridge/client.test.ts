import { beforeEach, expect, it, vi } from 'vitest';
import { connect, connectSettings } from './client';
import type { Command, Update, WireUpdate, Card } from './types';

const invoke = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/core', () => ({ invoke, Channel: class {} }));
let emit: (event: WireUpdate) => void;
let handle: (cmd: Command) => unknown;

beforeEach(() => {
  invoke.mockReset();
  invoke.mockImplementation(async (name, { events, command, client }) => {
    if (name === 'bridge_connect') {
      emit = (e) => events.onmessage(e);
      return 'connection:0';
    }
    expect(name).toBe('bridge_call');
    expect(client).toBe('connection');
    return handle(command);
  });
  handle = (cmd) => (cmd.op === 'open' ? { context: 'A', ratings: 'default' } : null);
});

function image() {
  const attrs = new Map<string, string>();
  return {
    getAttribute: (key: string) => attrs.get(key) ?? null,
    setAttribute: (key: string, value: string) => attrs.set(key, value),
    removeAttribute: (key: string) => attrs.delete(key),
  } as unknown as HTMLImageElement;
}

const card: Card = {
  selection: 'a',
  post: { site: 'danbooru', number: '9' },
  cache_errors: [],
  state: { status: 'ready', uri: 'booru-preview://localhost/test' },
};

it('removes decoded images synchronously and ignores late channel events', async () => {
  const receive = vi.fn();
  const api = await connect(receive);
  const el = image();
  const release = api.bindPreview(el, 'a');
  await api.visible(['a']);
  const event: Update = { kind: 'thumbnails', context: '0', revision: 1, cards: [card] };
  emit(event);
  expect(el.getAttribute('src')).toBe('booru-preview://localhost/test');
  await api.suggest('ab');
  handle = () => ({ context: 'B', ratings: [] });
  const changed = api.setRatings([]);
  expect(el.getAttribute('src')).toBeNull();
  receive.mockClear();
  emit(event);
  emit({ kind: 'suggestions', context: '0', revision: 1, state: { status: 'ready', items: [] } });
  expect(el.getAttribute('src')).toBeNull();
  expect(receive).not.toHaveBeenCalled();
  emit({ kind: 'queue', jobs: [] });
  expect(receive).toHaveBeenCalledOnce();
  await changed;
  release();
  await api.disconnect();
  receive.mockClear();
  emit({ kind: 'queue', jobs: [] });
  expect(receive).not.toHaveBeenCalled();
  await expect(api.jobs()).rejects.toMatchObject({ detail: { code: 'stale' } });
});

it('does not reattach expired sources to recycled image nodes', async () => {
  const api = await connect(() => {});
  const el = image();
  await api.visible(['a']);
  emit({ kind: 'thumbnails', context: '0', revision: 1, cards: [card] });
  const first = api.bindPreview(el, 'a');
  expect(el.getAttribute('src')).toBeTruthy();
  api.bindPreview(el, 'b');
  expect(el.getAttribute('src')).toBeNull();
  await api.visible(['b']);
  emit({ kind: 'thumbnails', context: '0', revision: 2, cards: [{ ...card, selection: 'b' }] });
  first();
  expect(el.getAttribute('src')).toBeTruthy();
  await api.visible([]);
  expect(el.getAttribute('src')).toBeNull();
});

it('orders context changes while letting new searches supersede slow ones', async () => {
  const api = await connect(() => {});
  let finish!: (page: unknown) => void;
  const slow = new Promise((resolve) => {
    finish = resolve;
  });
  const page = { posts: [], skipped: [], has_next: true };
  const calls: Command[] = [];
  handle = (cmd) => {
    calls.push(cmd);
    if (cmd.op === 'open') return { context: 'B', ratings: 'default' };
    if (cmd.op === 'search') return cmd.page === 1 ? slow : page;
    throw Error('unexpected command');
  };
  const open = api.open('danbooru');
  const first = api.search([], 1, 10);
  await open;
  await vi.waitFor(() => expect(calls).toHaveLength(2));
  expect(calls[1]).toMatchObject({ op: 'search', context: 'B' });
  await expect(api.search([], 2, 10)).resolves.toEqual(page);
  finish(page);
  await expect(first).rejects.toMatchObject({ detail: { code: 'stale' } });
});

it('keeps queue controls available during native folder selection and preserves partial success', async () => {
  const api = await connect(() => {});
  let fail!: (error: unknown) => void;
  const slow = new Promise((_, reject) => {
    fail = reject;
  });
  handle = (cmd) => (cmd.op === 'save_as' ? slow : { status: 'requested' });
  const single = api.saveAs('selected', false);
  expect(await api.cancel('2')).toEqual({ status: 'requested' });
  const detail = { code: 'metadata_failed', saved_file: { path: '/tmp/test', bytes_written: '9' } };
  fail(detail);
  await expect(single).rejects.toMatchObject({ detail });
});

it('ignores a late failure after switching sites and recovers from rejected commands', async () => {
  const api = await connect(() => {});
  await api.open('danbooru');
  let reject!: (reason: unknown) => void;
  const slow = new Promise((_, fail) => {
    reject = fail;
  });
  handle = (cmd) => {
    if (cmd.op === 'search') return slow;
    if (cmd.op === 'retry') throw 'internal error';
    return { context: 'C', ratings: 'default' };
  };
  const page = api.search([], 1, 10);
  await Promise.resolve();
  await api.open('yande.re');
  reject({ code: 'transport' });
  await expect(page).rejects.toMatchObject({ detail: { code: 'stale' } });
  await expect(api.retry('missing')).rejects.toMatchObject({ detail: { code: 'unavailable' } });
  expect(await api.ratings()).toBe('default');
});

it('appends without clearing visible previews and retries from the last successful revision', async () => {
  const api = await connect(() => {});
  await api.open('yande.re');
  const page = { posts: [], skipped: [], has_next: true };
  const calls: Command[] = [];
  handle = (cmd) => {
    if (cmd.op === 'load_more') {
      calls.push(cmd);
      if (calls.length === 1) throw { code: 'transport' };
    }
    return page;
  };
  await api.search([], 1, 50);
  const el = image();
  api.bindPreview(el, 'a');
  await api.visible(['a']);
  emit({ kind: 'thumbnails', context: 'A', revision: 3, cards: [card] });
  expect(el.getAttribute('src')).toBeTruthy();
  await expect(api.loadMore()).rejects.toMatchObject({ detail: { code: 'transport' } });
  await api.loadMore();
  expect(calls).toMatchObject([
    { after: 2, revision: 3 },
    { after: 2, revision: 4 },
  ]);
  expect(el.getAttribute('src')).toBeTruthy();
  await api.search(['sky'], 1, 50);
  expect(el.getAttribute('src')).toBeNull();
});

it('accepts samples across scroll, never after closing and reopening a post', async () => {
  const receive = vi.fn();
  const api = await connect(receive);
  await api.visible(['a'], 'a');
  await api.visible(['b', 'a'], 'a');
  const sample: Update = {
    kind: 'sample',
    context: '0',
    revision: 1,
    selection: 'a',
    uri: 'booru-preview://localhost/one',
  };
  emit(sample);
  expect(receive).toHaveBeenCalledWith(sample);
  await api.visible(['a']);
  await api.visible(['a'], 'a');
  receive.mockClear();
  emit(sample);
  emit({ ...sample, uri: null });
  expect(receive).not.toHaveBeenCalled();
  emit({ ...sample, revision: 4, uri: null });
  expect(receive).toHaveBeenCalledOnce();
});

it('writes credentials only through Settings and opens main by site ID', async () => {
  const receive = vi.fn();
  const api = await connect(receive);
  invoke.mockImplementationOnce(async () => 'connection');
  const settings = await connectSettings(() => {});
  const commands: Command[] = [];
  handle = (cmd) => {
    commands.push(cmd);
    return cmd.op === 'open' ? { context: 'G', ratings: 'default' } : null;
  };
  await settings.saveGelbooru('12', 'example');
  await api.open('gelbooru');
  expect(commands).toEqual([
    { op: 'save_gelbooru', user_id: '12', api_key: 'example' },
    { op: 'open', site: 'gelbooru' },
  ]);
  expect(receive.mock.calls).toEqual([[{ kind: 'reset' }]]);
});

it('rejects events from a different tab even with matching revision and null sample', async () => {
  const receive = vi.fn();
  const api = await connect(receive);
  await api.open('danbooru');
  await api.visible(['a'], 'a');
  const el = image();
  api.bindPreview(el, 'a');
  receive.mockClear();
  emit({ kind: 'thumbnails', revision: 2, context: 'other', cards: [card] });
  emit({ kind: 'sample', revision: 2, context: 'other', selection: 'a', uri: null });
  expect(el.getAttribute('src')).toBeNull();
  expect(receive).not.toHaveBeenCalled();
  emit({ kind: 'thumbnails', revision: 2, context: 'A', cards: [card] });
  expect(el.getAttribute('src')).toBeTruthy();
  emit({ kind: 'invalidated', context: '9', ratings: [] });
  expect(receive).toHaveBeenLastCalledWith({ kind: 'reset', ratings: [] });
  expect(el.getAttribute('src')).toBeNull();
  emit({ kind: 'disconnected' });
  await expect(api.jobs()).rejects.toMatchObject({ detail: { code: 'stale' } });
});

it('uses the invalidated context when reopening after Settings saves an account', async () => {
  const receive = vi.fn();
  const api = await connect(receive);
  await api.open('gelbooru');
  emit({ kind: 'invalidated', context: '12', ratings: ['general'] });
  emit({ kind: 'account_saved' });
  await api.open('gelbooru');
  expect(invoke.mock.calls.at(-1)?.[1].context).toBe('12');
  expect(receive).toHaveBeenCalledWith({ kind: 'account_saved' });
});

it('refuses unscoped preview events', async () => {
  const api = await connect(() => {});
  await api.visible(['a']);
  const el = image();
  api.bindPreview(el, 'a');
  emit({ kind: 'thumbnails', revision: 1, cards: [card] } as WireUpdate);
  expect(el.getAttribute('src')).toBeNull();
});
it('rejects outgoing tab input while a new context is being activated', async () => {
  const api = await connect(() => {});
  const calls: string[] = [];
  handle = (cmd) => {
    calls.push(cmd.op);
    return { context: 'B', revision: 0, after: null };
  };
  const transition = api.activate('2');
  const results = await Promise.allSettled([
    transition,
    api.search(['sky'], 1, 50, true),
    api.suggest('sky'),
  ]);
  expect(results.map((x) => x.status)).toEqual(['fulfilled', 'rejected', 'rejected']);
  expect(calls).toEqual(['activate']);
});

it('drops old media before refreshing the active filter only', async () => {
  const receive = vi.fn();
  const api = await connect(receive);
  const el = image();
  api.bindPreview(el, 'a');
  await api.visible(['a']);
  emit({ kind: 'thumbnails', context: '0', revision: 1, cards: [card] });
  expect(el.getAttribute('src')).toBeTruthy();
  emit({ kind: 'filtered', context: '9' });
  expect(el.getAttribute('src')).toBeTruthy();
  emit({ kind: 'filtered', context: '0' });
  expect(el.getAttribute('src')).toBeNull();
  emit({ kind: 'thumbnails', context: '0', revision: 1, cards: [card] });
  expect(el.getAttribute('src')).toBeNull();
});
it('discards late library responses after a policy change', async () => {
  const api = await connect(() => {});
  let finish!: () => void;
  const wait = new Promise<void>((resolve) => {
    finish = resolve;
  });
  handle = () => wait;
  const result = api.bookmarks({
    op: 'bookmark_list',
    view: 'all',
    offset: 0,
    query: '',
    recent: true,
  });
  emit({ kind: 'invalidated', context: '7', refresh: true, ratings: [] });
  finish();
  await expect(result).rejects.toMatchObject({ detail: { code: 'stale' } });
});
