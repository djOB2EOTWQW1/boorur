import { expect, it } from 'vitest';
import { columnsFor, reflow, maxCards, step, count } from './layout';

it('fits whole columns including their inner gaps', () => {
  expect([0, 179, 371, 372, 800, 1200, 1920, 2560].map(columnsFor)).toEqual([
    1, 1, 1, 2, 4, 6, 10, 13,
  ]);
});
it('keeps the first card in the new leading row, preserving partial scroll', () => {
  for (const from of [4, 6, 10, 13])
    for (const to of [4, 6, 10, 13]) {
      const anchor = 307 * from;
      const { top } = reflow(307 * step + 31, from, to);
      expect(top % step).toBe(31);
      expect(Math.floor(top / step) * to).toBeLessThanOrEqual(anchor);
      expect((Math.floor(top / step) + 1) * to).toBeGreaterThan(anchor);
    }
  expect(reflow(-1, 13, 4).top).toBe(0);
});
it('bounds the DOM even on wide displays', () => {
  expect(maxCards(1440, 13)).toBe(14 * 13);
  expect(maxCards(500, 4)).toBeLessThan(count / 100);
});
it('preserves a card across a continuous resize and resets after scrolling', () => {
  let pos = { top: 385 * step + 12, anchor: -1 };
  let from = 13;
  for (const to of [4, 6, 10, 13, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]) {
    pos = reflow(pos.top, from, to, pos.anchor);
    expect(pos.anchor).toBe(5005);
    from = to;
  }
  expect(pos.top).toBe(385 * step + 12);
  expect(reflow(pos.top + step, 13, 4, pos.anchor).anchor).toBe(5018);
});
