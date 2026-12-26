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

it('includes a glyph for each top level command and a retry hint in the viewer', async () => {
  const { viewerText, icons } = await import('./image');
  const rows = imageMenu({ tags: [] } as unknown as SearchPost, false);
  for (const [i, row] of rows.entries()) {
    if (row.parent && rows.findIndex((r) => r.parent === row.parent) !== i) continue;
    expect(icons[row.action]).toBeTruthy();
  }
  expect(viewerText.retry).toContain('Retry');
});
