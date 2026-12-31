import { beforeEach, expect, it, vi } from 'vitest';
import { connect, connectSettings } from './client';
import { capabilitiesFixture } from './capabilities.fixture';
import { feedActionAvailable } from '../actions/availability';
import { resolveKey } from '../actions/keyboard';
import { imageGesture } from '../actions/pointer';
import { activate } from '../actions/registry';
import { imageMenu } from '../menu/image';
import { playbackReason } from '../video/state';
import { availabilityReason } from '../text/bridge';
import type { Capabilities, Command, SearchPost, Update, WireUpdate, Card } from './types';

const invoke = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/core', () => ({ invoke, Channel: class {} }));
let emit: (event: WireUpdate) => void;
let handle: (cmd: Command) => unknown;
let capabilities: Capabilities;

beforeEach(() => {
  invoke.mockReset();
  capabilities = capabilitiesFixture();
  invoke.mockImplementation(async (name, { events, command, client }) => {
    if (name === 'bridge_connect') {
      emit = (e) => events.onmessage(e);
      return { client: 'connection', context: '0', capabilities };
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
  invoke.mockImplementationOnce(async () => ({ client: 'connection', context: '', capabilities }));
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

it.each(['available', 'unsupported_platform'] as const)(
  'uses the connection capabilities for image commands, keyboard and IPC (%s)',
  async (status) => {
    capabilities = capabilitiesFixture(status);
    const available = status === 'available';
    const api = await connect(() => {});
    const settings = await connectSettings(() => {});
    const post: SearchPost = {
      selection: 'a',
      post: { site: 'danbooru', number: '9' },
      rating: 'general',
      tags: [{ name: 'sky', category: 'general' }],
      has_preview: true,
      has_original: true,
      playback_kind: 'video',
    };
    const rows = imageMenu(post, false, api.capabilities);
    for (const action of ['viewer', 'window', 'page', 'image', 'tags', 'id', 'browser']) {
      const row = rows.find((item) => item.action === action);
      expect(row?.enabled).toBe(available);
      expect(row?.reason).toBe(available ? undefined : 'Unavailable on this platform.');
    }
    for (const action of ['preview', 'download', 'save']) {
      expect(rows.find((item) => item.action === action)?.enabled).toBe(true);
    }
    const key = {
      key: 'Enter',
      defaultPrevented: false,
      repeat: false,
      isComposing: false,
      altKey: false,
      ctrlKey: false,
      metaKey: false,
      shiftKey: false,
    };
    const enabled = feedActionAvailable(api.capabilities);
    expect(resolveKey(key, false, 'feed', enabled)).toBe(available ? 'feed.view' : undefined);
    activate({ 'post.openPage': ['F8'] });
    try {
      expect(resolveKey({ ...key, key: 'F8' }, false, 'feed', enabled)).toBe(
        available ? 'post.openPage' : undefined,
      );
    } finally {
      activate({});
    }
    expect(imageGesture({ ...key, button: 0, detail: 2 }, enabled)).toBe(
      available ? 'feed.view' : undefined,
    );
    expect(playbackReason(post, api.capabilities, false, false)).toBe(
      available ? undefined : 'Unavailable on this platform.',
    );
    const operations = [
      ['viewer', () => api.viewer('a', false, rows, 0)],
      ['viewer', () => api.viewer('a', true, rows, 0)],
      ['open_post', () => api.openPost('a'), { selection: 'a' }],
      ['copy_post', () => api.copyPost('a', 'id')],
      ['open_saved', () => api.openSaved('1')],
      [
        'playback_open',
        () =>
          api.playback(
            'a',
            1,
            { x: 0, y: 0, width: 1, height: 1, viewport: 1, feed: false },
            rows,
            false,
          ),
      ],
      [
        'service',
        () => settings.service({ kind: 'open_folder', class: 'settings' }),
        { action: { kind: 'open_folder', class: 'settings' } },
      ],
      ['service', () => settings.service({ kind: 'github' }), { action: { kind: 'github' } }],
      ['service', () => settings.service({ kind: 'issue' }), { action: { kind: 'issue' } }],
    ] as const;
    for (const [op, call, fields] of operations) {
      invoke.mockClear();
      if (available) {
        await expect(call()).resolves.toBeNull();
        expect(invoke).toHaveBeenCalledWith(
          'bridge_call',
          expect.objectContaining({ command: expect.objectContaining({ op, ...fields }) }),
        );
      } else {
        await expect(call()).rejects.toMatchObject({
          detail: { code: 'command_unavailable', reason: 'unsupported_platform' },
        });
        expect(invoke).not.toHaveBeenCalled();
      }
    }
  },
);

it('reports clipboard failures from Rust through the image menu error formatter', async () => {
  const { describe } = await import('../text/search');
  const api = await connect(() => {});
  for (const [code, message] of [
    ['clipboard_busy', 'The clipboard is busy. Try again.'],
    ['clipboard_empty', 'There is nothing to copy.'],
    ['clipboard_failed', 'Could not copy to the clipboard. Try again.'],
  ]) {
    invoke.mockRejectedValueOnce({ code });
    const report = vi.fn();
    await api.copyPost('a', 'id').catch((error: unknown) => report(describe(error)));
    expect(report).toHaveBeenCalledExactlyOnceWith(message);
  }
});

it('explains unavailable memory measurements while Settings can edit the idle timeout', async () => {
  capabilities = { ...capabilities, memory: 'memory_measurement_unavailable' };
  handle = () => ({ preferences: { unload_minutes: 1, unload_mib: 768 } });
  const api = await connectSettings(() => {});
  expect(availabilityReason(api.capabilities.memory)).toContain('Windows and WebView2');
  await api.editPreferences('1', { kind: 'unload', minutes: 1, mib: 768 });
  expect(invoke).toHaveBeenLastCalledWith(
    'bridge_call',
    expect.objectContaining({
      command: {
        op: 'edit_preferences',
        revision: '1',
        edit: { kind: 'unload', minutes: 1, mib: 768 },
      },
    }),
  );
});

it('shows missing dependencies separately from missing media and private playback', () => {
  const post = { has_original: true, playback_kind: 'video' } as SearchPost;
  const noPlayers = {
    ...capabilitiesFixture(),
    video: 'missing_libmpv',
    external_player: 'missing_external_mpv',
  } as const;
  expect(playbackReason(post, noPlayers, false, false)).toContain('libmpv.so.2');
  expect(playbackReason(post, noPlayers, true, false)).toContain('/usr/bin/mpv');
  expect(
    playbackReason({ ...post, playback_kind: 'animation' }, noPlayers, false, false),
  ).toBeUndefined();
  expect(playbackReason(post, capabilitiesFixture(), true, true)).toContain('private');
  expect(
    playbackReason({ ...post, has_original: false }, capabilitiesFixture(), false, false),
  ).toBeTruthy();
});
