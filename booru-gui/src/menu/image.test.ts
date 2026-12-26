import { expect, it } from 'vitest';
import { imageMenu } from './image';
import type { SearchPost } from '../bridge/types';
it('keeps the approved four groups and requires confirmed categories', () => {
  const post = {
    tags: [
      { name: 'a', category: 'artist' },
      { name: 'b', category: null },
    ],
    has_original: false,
  } as SearchPost;
  const items = imageMenu(post, false);
  expect([...new Set(items.map((i) => i.group))]).toEqual([0, 1, 2, 3]);
  expect(items.filter((i) => i.parent === 'Search' && i.enabled).map((i) => i.action)).toEqual([
    'artist',
  ]);
  expect(items.find((i) => i.action === 'why')?.enabled).toBe(false);
  expect(items.find((i) => i.action === 'image')?.enabled).toBe(false);
});
