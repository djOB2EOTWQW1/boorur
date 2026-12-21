import { expect, it } from 'vitest';
import { anchorAt, gap, geometry, nearEnd, position, visible } from './layout';

it('fits whole images into the measured column width', () => {
  const g = geometry(612);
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

it.each([
  [3516, 2144, 1],
  [3516, 2144, 10],
  [7360, 4200, 3],
  [980, 850, 3],
])(
  'keeps the last card reachable in a %i × %i viewport with %i:1 previews',
  (width, height, ratio) => {
    const layout = geometry(width, height);
    const size = layout.height(ratio, 1);
    const items = Array.from({ length: 1500 }, (_, index) => {
      const start = Math.floor(index / layout.columns) * (size + gap);
      return { index, start, end: start + size };
    });
    const top = items.at(-1)!.end - height;
    expect(visible(items, top, height).at(-1)?.index).toBe(1499);
    expect(
      items.filter((item) => item.end > top && item.start < top + height).length,
    ).toBeLessThanOrEqual(128);
  },
);

it('allows space for a pinned preview and a sample for very wide images', () => {
  const layout = geometry(380, 1000, 126);
  const height = layout.height(200, 1);
  expect(layout.columns * (Math.ceil(1000 / (height + gap)) + 1)).toBeLessThanOrEqual(126);
});

it('scales cards independently and keeps the approved 6 px gap', () => {
  const ordinary = geometry(624, 0, 128, 1);
  const larger = geometry(624, 0, 128, 1.5);
  expect(larger.columns).toBeLessThan(ordinary.columns);
  expect(larger.width).toBeGreaterThan(ordinary.width);
  expect(ordinary.width * ordinary.columns + (ordinary.columns - 1) * 6).toBeCloseTo(624);
});

import { rowCells } from './layout';
it.each([126, 128])(
  'keeps both row layouts within %i slots through a partial last row',
  (capacity) => {
    const g = geometry(3516, 2144, capacity, 0.6);
    for (const mode of [1, 2]) {
      let y = 0;
      const cards = [];
      const dims = new Map<number, [number, number]>([
        [0, [4, 1]],
        [1, [1, 4]],
      ]);
      for (let i = 0; i < 1501; i += g.columns) {
        const row = rowCells(g, mode, i, 1501, dims);
        if (!i) {
          expect(row[0]!.width === row[1]!.width).toBe(mode === 1);
          expect(row.at(-1)!.left + row.at(-1)!.width).toBeCloseTo(3516);
        }
        for (const cell of row) cards.push({ ...cell, start: y, end: y + cell.size });
        y += row[0]!.size + gap;
      }
      expect(visible(cards, y - 2144, 2144, capacity).at(-1)?.index).toBe(1500);
    }
  },
);
import { scrollAnchor } from './layout';
it('drops an old restoration marker after manual scrolling and Home', () => {
  const cards = [{ index: 4, start: 100, end: 180 }];
  const state = scrollAnchor(cards, 125, 0);
  expect(state.anchor).toEqual({ index: 4, offset: 25 });
  expect(state.restored).toBeUndefined();
  expect(scrollAnchor(cards, 0, state.restored).anchor).toBeUndefined();
});
