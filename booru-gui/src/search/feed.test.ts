import { expect, it, vi } from 'vitest';
import type { Page, SearchPost } from '../bridge/types';
import { Feed, type Snapshot } from './feed';
import { token, complete, splitTags, toggle, available } from './tags';

function page(selection: string, has_next = true): Page {
  const post: SearchPost = {
    selection,
    post: { site: 'yande.re', number: selection },
    rating: 'safe',
    tags: [],
    has_preview: true,
    has_original: true,
  };
  return { posts: selection ? [post] : [], skipped: [], has_next };
}
function setup() {
  let view!: Snapshot;
  const api = {
    search: vi.fn(async (_tags: string[], _page: number, _size: number) => page('1')),
    loadMore: vi.fn(async () => page('2', false)),
  };
  const feed = new Feed(api, (s) => (view = s));
  return {
    feed,
    api,
    get state() {
      return view;
    },
  };
}
it('requests 50, keeps the feed after an error and retries only on demand', async () => {
  const x = setup();
  await x.feed.start(['sky']);
  expect(x.api.search).toHaveBeenCalledWith(['sky'], 1, 50);
  x.api.loadMore.mockRejectedValueOnce(new Error('offline'));
  await Promise.all([x.feed.more(), x.feed.more()]);
  expect(x.state).toMatchObject({ phase: 'failed', continuationFailed: true });
  expect(x.state.posts.map((p) => p.selection)).toEqual(['1']);
  await x.feed.more();
  expect(x.api.loadMore).toHaveBeenCalledTimes(1);
  await x.feed.resume();
  await x.feed.more();
  expect(x.state.phase).toBe('end');
  expect(x.state.posts.map((p) => p.selection)).toEqual(['1', '2']);
  expect(x.api.loadMore).toHaveBeenCalledTimes(2);
});
it('pauses on a filtered or duplicate-only page, with explicit continuation', async () => {
  const x = setup();
  x.api.search.mockResolvedValueOnce(page(''));
  await x.feed.start([]);
  await x.feed.more();
  expect(x.state.phase).toBe('paused');
  expect(x.api.loadMore).not.toHaveBeenCalled();
  await x.feed.resume();
  expect(x.state.phase).toBe('end');
});
it('retries the first page with the submitted tags and ignores stale continuations', async () => {
  const x = setup();
  x.api.search.mockRejectedValueOnce(new Error('timeout'));
  await x.feed.start(['sky']);
  await x.feed.resume();
  expect(x.api.search).toHaveBeenLastCalledWith(['sky'], 1, 50);
  let finish!: (page: Page) => void;
  const late = new Promise<Page>((resolve) => {
    finish = resolve;
  });
  x.api.loadMore.mockReturnValueOnce(late);
  const pending = x.feed.more();
  x.api.search.mockResolvedValueOnce(page('3'));
  await x.feed.start([]);
  finish(page('4'));
  await pending;
  expect(x.state.posts.map((p) => p.selection)).toEqual(['3']);
  expect(x.state.phase).toBe('ready');
});
it('uses only the prefix up to the caret and replaces the whole active token', () => {
  const query = 'cloud  skxx blue';
  expect(token(query, 9).prefix).toEqual('sk');
  expect(complete(query, 9, 'sky', 'sk', 9)).toEqual({ value: 'cloud  sky blue', caret: 11 });
  expect(complete('空色', 2, '空色の花', '空色', 2)).toEqual({ value: '空色の花 ', caret: 5 });
  expect(splitTags('  sky\u3000blue\t ')).toEqual(['sky', 'blue']);
  expect(splitTags('  ')).toEqual([]);
});
it('preserves hidden ratings across sites and permits an empty choice', () => {
  expect(available('gelbooru')).toEqual(['general', 'sensitive', 'questionable', 'explicit']);
  expect(available('danbooru')).toEqual(['general', 'sensitive', 'questionable', 'explicit']);
  expect(available('yande.re')).toEqual(['safe', 'questionable', 'explicit']);
  expect(toggle('default', 'safe')).toEqual(['general']);
  expect(toggle(['safe'], 'safe')).toEqual([]);
  expect(toggle([], 'explicit')).toEqual(['explicit']);
});

it('rejects a stale suggestion after selection or moving the caret', () => {
  expect(complete('cloud sk', 0, 'sky', 'sk', 8)).toBeUndefined();
  expect(complete('cloud sk', 5, 'sky', 'sk', 5)).toBeUndefined();
  expect(complete('cloud sk', 8, 'sky', 'sk', 8)).toEqual({ value: 'cloud sky ', caret: 10 });
});
it('restores without automatic paging and continues on demand', async () => {
  const x = setup();
  x.feed.restore(page('1').posts, true);
  x.feed.more();
  expect(x.api.loadMore).not.toHaveBeenCalled();
  await x.feed.resume();
  expect(x.state.posts.length).toBe(2);
  expect(x.api.search).not.toHaveBeenCalled();
});
it('preserves hidden totals on continuation errors without exposing query details', async () => {
  const x = setup();
  x.api.search.mockResolvedValueOnce({ ...page('1'), hidden: 4 });
  await x.feed.start(['secret']);
  x.api.loadMore.mockRejectedValueOnce(new Error('secret'));
  await x.feed.more();
  expect(x.state.hidden).toBe(4);
  expect(x.state.failureTime).toBeGreaterThan(0);
});
import { cardFailures } from './feed';
it('groups shared transport errors and preserves independent card failures', () => {
  const issues = cardFailures(
    (['transport', 'transport', 'thumbnail_failed'] as const).map((code, index) => ({
      selection: String(index),
      post: { site: 'danbooru', number: String(index) },
      state: { status: 'failed', error: { code } },
      cache_errors: [],
    })),
  );
  expect(issues.network).toBe(true);
  expect([...issues.messages.keys()]).toEqual(['2']);
});
it('preserves the reveal token on continuation and pauses when all posts are hidden', async () => {
  const x = setup();
  x.api.search.mockResolvedValueOnce({ ...page(''), hidden: 3, token: 'a', shown: false });
  await x.feed.start([]);
  expect(x.state).toMatchObject({ token: 'a', phase: 'paused', shown: false });
  x.feed.restore(page('1').posts, true, 3, true, 'b');
  x.api.loadMore.mockRejectedValueOnce(new Error());
  await x.feed.resume();
  expect(x.state).toMatchObject({ token: 'b', shown: true, hidden: 3 });
});

it('retains the first-page retry when rules change while searching', async () => {
  const x = setup();
  x.api.search.mockRejectedValueOnce(new Error('offline'));
  const pending = x.feed.start(['sky']);
  await x.feed.settled();
  x.feed.refilter([], false, 0, false, 'changed');
  await pending;
  expect(x.state.phase).toBe('failed');
  await x.feed.resume();
  expect(x.api.search).toHaveBeenCalledTimes(2);
  expect(x.api.loadMore).not.toHaveBeenCalled();
});
it('keeps new permissions when a continuation fails during refiltering', async () => {
  const x = setup();
  await x.feed.start([]);
  x.api.loadMore.mockRejectedValueOnce(new Error('offline'));
  void x.feed.more();
  await x.feed.settled();
  x.feed.refilter(page('new').posts, true, 1, true, 'changed');
  expect(x.state.phase).toBe('failed');
  await x.feed.resume();
  expect(x.state.posts.map((p) => p.selection)).toEqual(['new', '2']);
});
it('revokes cached posts if synchronizing a filter fails without repeating the search', async () => {
  const x = setup();
  await x.feed.start([]);
  x.feed.revoke();
  expect(x.state.posts).toEqual([]);
  expect(x.state.token).toBeUndefined();
  expect(x.api.search).toHaveBeenCalledOnce();
});
it('limits copied diagnostic text to safe fields', async () => {
  const { safeText } = await import('./details');
  const text = safeText(
    { code: 'metadata_failed', saved_file: { path: '/marker', bytes_written: '1' } },
    100,
    'metadata',
  );
  expect(text).toContain('metadata_failed');
  expect(text).not.toContain('marker');
});
