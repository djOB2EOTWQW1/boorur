import { expect, it } from 'vitest';
import {
  initialFolders,
  flatTree,
  changeFolder,
  windowRows,
  transfer,
  restorePages,
  bookmarkFocus,
} from './library';
it('keeps existing links and deduplicates matching tag rules', () => {
  expect(initialFolders({ members: ['a', 'b'], suggested: ['b', 'c'] })).toEqual(['a', 'b', 'c']);
});
it('search keeps parent paths and original sibling order', () => {
  const items = ['a', 'b', 'c'].map((id, i) => ({
    name: id,
    id,
    parent: i ? 'a' : null,
    count: 0,
  }));
  expect(flatTree(items, 'c').map((f) => f.path)).toEqual(['a / c']);
  expect(flatTree(items, '').map((f) => f.id)).toEqual(['a', 'b', 'c']);
});
it('reaches the last post and shares the bounded viewport with covers', () => {
  const end = windowRows(10003, 200000, 2400, 800);
  expect(end.end).toBe(10003);
  expect(end.end - end.start).toBeLessThanOrEqual(128);
  expect(windowRows(0, 0, 320, 500).end).toBe(0);
});
it('adds from All and only removes a single membership from a folder', () => {
  expect(transfer('a:1', 'all', 'unsorted')).toBeUndefined();
  expect(transfer('a:1', 'all', 'b')).toEqual({ kind: 'move', key: 'a:1', from: 'all', to: 'b' });
  expect(transfer('a:1', 'b', 'unsorted')).toEqual({
    kind: 'move',
    key: 'a:1',
    from: 'b',
    to: null,
  });
});
it('changes just the visible checkbox while filtered folders stay selected', () => {
  const selected = initialFolders({ members: ['a', 'b'], suggested: ['c'] });
  const partial = changeFolder(selected, 'a', false);
  expect(partial).toEqual(['b', 'c']);
  expect(changeFolder(partial, 'a', true)).toEqual(['b', 'c', 'a']);
});
it('restores loaded pages after moving a post and refuses mixed revisions', async () => {
  const load = (offset: number) =>
    Promise.resolve({
      revision: 'new',
      total: 405,
      posts: Array.from({ length: 200 }, (_, i) => offset + i),
    });
  const result = await restorePages(load, 400);
  expect(result.posts).toHaveLength(400);
  expect(result.posts[201]).toBe(201);
  await expect(
    restorePages(async (offset) => ({ ...(await load(offset)), revision: String(offset) }), 400),
  ).rejects.toThrow();
});

it('discards late bookmark previews and clears focus on entering selection mode', async () => {
  const focus = bookmarkFocus<string>();
  const updates: string[] = [];
  let finish!: (value: string) => void;
  const first = focus.load(
    () => new Promise<string>((resolve) => (finish = resolve)),
    (value) => updates.push(value),
    () => {},
  );
  await focus.load(
    async () => 'second',
    (value) => updates.push(value),
    () => {},
  );
  finish('first');
  await first;
  const pending = focus.load(
    async () => 'selection mode',
    (value) => updates.push(value),
    () => {},
  );
  focus.clear();
  await pending;
  expect(updates).toEqual(['second']);
});
