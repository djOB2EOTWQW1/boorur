import { expect, it } from 'vitest';
import { distribution } from './metrics';

it('reports nearest-rank percentiles without reordering input', () => {
  const values = [150, 21, ...Array<number>(17).fill(16), 20];
  expect(distribution(values)).toEqual({ n: 20, p50: 16, p95: 21, max: 150 });
  expect(values[0]).toBe(150);
});

it('represents the run without images as zero measurements', () => {
  expect(distribution([])).toEqual({ n: 0, p50: 0, p95: 0, max: 0 });
});
