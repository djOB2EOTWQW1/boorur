import { expect, it } from 'vitest';
import { MediaPages, canOpen, removalTargets } from './model';
import type { LocalMediaEntry } from '../bridge/types';

const row = (id: string): LocalMediaEntry => ({
  id,
  binding: 'version-' + id,
  post: { site: 'danbooru', number: '18446744073709551615' },
  name: 'art.png',
  path: '/' + id + '/art.png',
  bytes: '100',
  rating: 'general',
  status: 'ready',
  tags: [{ name: 'sky', category: null }],
});

it('keeps copies separate and ignores a late page after a new search', async () => {
  const pages = new MediaPages();
  const initial = await pages.fetch(async () => ({ entries: [row('3'), row('2')], more: true }));
  expect(initial?.entries.map((item) => item.id)).toEqual(['3', '2']);
  let resolve!: (p: { entries: LocalMediaEntry[]; more: boolean }) => void;
  const old = new Promise<{ entries: LocalMediaEntry[]; more: boolean }>(
    (done) => (resolve = done),
  );
  const waiting = pages.fetch(() => old, initial?.entries);
  const result = await pages.fetch(async () => ({ entries: [row('4')], more: false }));
  resolve({ entries: [row('1')], more: false });
  expect(await waiting).toBeUndefined();
  expect(result?.entries.map((item) => item.id)).toEqual(['4']);
});

it('only enables opening for a verified file', () => {
  expect(canOpen(row('1'))).toBe(true);
  for (const status of ['missing', 'changed', 'unavailable', 'unsupported'] as const) {
    expect(canOpen({ ...row('1'), status })).toBe(false);
  }
});

it('uses the checked copies only when the context menu opens on a checked row', () => {
  const files = [row('3'), row('2'), row('1')];
  expect(removalTargets(files, ['1', '3'], files[0])).toEqual([files[0], files[2]]);
  expect(removalTargets(files, ['1', '3'], files[1])).toEqual([files[1]]);
  expect(removalTargets(files, [], files[2])).toEqual([files[2]]);
  expect(removalTargets(files, ['9', '3'])).toEqual([files[0]]);
});
