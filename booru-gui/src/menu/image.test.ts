import { expect, it } from 'vitest';
import { imageMenu as menu } from './image';
import { capabilitiesFixture } from '../bridge/capabilities.fixture';
import type { SearchPost } from '../bridge/types';
const imageMenu = (post: SearchPost, unavailable: boolean) =>
  menu(post, unavailable, capabilitiesFixture());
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
  expect(viewerText().retry).toContain('Retry');
});

it('explains unavailable actions when moving media has no source', () => {
  const rows = imageMenu(
    { media: { kind: 'animation' }, tags: [], has_original: false } as unknown as SearchPost,
    true,
  );
  expect(rows.find((i) => i.action === 'viewer')?.enabled).toBe(false);
  for (const row of rows.filter((i) => !i.enabled)) expect(row.reason).toBeTruthy();
});
it('opens confirmed moving media', () => {
  for (const kind of ['animation', 'video']) {
    const post = { media: { kind }, has_original: true, tags: [] } as unknown as SearchPost;
    expect(imageMenu(post, false).find((i) => i.action === 'viewer')?.enabled).toBe(true);
  }
});
it('enables all four copy items only when the platform and the post supply them', () => {
  const post = { has_original: true, tags: [{ name: 'небо', category: null }] } as SearchPost;
  const copy = (rows: ReturnType<typeof imageMenu>) => rows.filter((row) => row.parent === 'Copy');
  expect(copy(imageMenu(post, false)).map(({ action, enabled }) => [action, enabled])).toEqual([
    ['page', true],
    ['image', true],
    ['tags', true],
    ['id', true],
  ]);
  expect(
    copy(imageMenu({ ...post, has_original: false, tags: [] }, false))
      .filter((row) => row.enabled)
      .map((row) => row.action),
  ).toEqual(['page', 'id']);
  const unsupported = { ...capabilitiesFixture(), copy_post: 'unsupported_platform' } as const;
  expect(copy(menu(post, false, unsupported)).filter((row) => row.enabled)).toEqual([]);
});
it('limits the displayed hint without losing the shortcuts in the profile', async () => {
  const { activate, lookup } = await import('../actions/registry');
  activate({ 'post.saveAs': Array.from({ length: 10 }, (_, i) => 'Ctrl+Shift+F' + (i + 1)) });
  try {
    const rows = imageMenu({ tags: [] } as unknown as SearchPost, false);
    expect(rows.every((r) => new TextEncoder().encode(r.label).length < 128)).toBe(true);
    expect(lookup('Ctrl+Shift+F10', 'feed')?.id).toBe('post.saveAs');
  } finally {
    activate({});
  }
});
