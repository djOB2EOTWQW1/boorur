import { expect, it } from 'vitest';
import { panelWidth } from './resize';
it('leaves room for the feed on small windows and clamps drags', () => {
  expect(panelWidth(500, 582)).toBeLessThanOrEqual(360);
  expect(panelWidth(-20, 582)).toBeGreaterThanOrEqual(250);
  expect(panelWidth(450, 1000)).toBe(450);
});
