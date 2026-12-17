import { expect, it } from 'vitest';
import { anchorAt, geometry, nearEnd, position, visible } from './layout';

it('fits whole images into the measured column width', () => {
  const g = geometry(624);
  expect(g.columns).toBe(3);
  expect(g.width).toBe(200);
  expect(g.height(600, 1800)).toBe(600);
  expect(g.height(1920, 1080)).toBeCloseTo(112.5);
  expect(g.height(1080, 1920)).toBeCloseTo(355.556);
  expect(g.height(0, 0)).toBe(200);
  expect(geometry(160).columns).toBe(1);
});

it('keeps the original upper anchor through repeated width changes', () => {
  const cards = [
    { index: 5, start: 100, end: 500 },
    { index: 6, start: 200, end: 310 },
    { index: 7, start: 222, end: 450 },
  ];
  const anchor = anchorAt(cards, 220);
  expect(anchor).toEqual({ index: 6, offset: 20 });
  expect(position(anchor!, { start: 600, end: 700 })).toBe(620);
  expect(position(anchor!, { start: 475, end: 650 })).toBe(495);
  expect(anchorAt(cards, 0)).toBeUndefined();
});

it('requests only intersecting cards in display order, never over 128', () => {
  const items = Array.from({ length: 10000 }, (_, index) => ({
    index,
    start: index * 10,
    end: index * 10 + 10,
  }));
  expect(visible(items, 50, 21).map((x) => x.index)).toEqual([5, 6, 7]);
  expect(visible(items, 300, 2000)).toHaveLength(128);
});
it('preloads within one and a half viewports of the end', () => {
  expect(nearEnd(799, 800, 2800)).toBe(false);
  expect(nearEnd(800, 800, 2800)).toBe(true);
  expect(nearEnd(0, 0, 0)).toBe(false);
});
