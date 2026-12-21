import { expect, it } from 'vitest';
import { panelWidth } from './resize';
it('leaves room for the feed on small windows and clamps drags', () => {
  expect(panelWidth(500, 582)).toBeLessThanOrEqual(360);
  expect(panelWidth(-20, 582)).toBeGreaterThanOrEqual(250);
  expect(panelWidth(450, 1000)).toBe(450);
});
import { groupTags } from './groups';
import { artHeight } from './resize';
it('resets the panel to 40 percent and reserves space for the lower pane', () => {
  expect(panelWidth(0, 1200)).toBe(480);
  expect(artHeight(900, 400)).toBeLessThanOrEqual(320);
  expect(artHeight(null, 600)).toBe(360);
});
it('keeps duplicates and unknown categories distinct from general', () => {
  const sky = { name: 'sky', category: null };
  expect(groupTags([sky, { ...sky, category: 'general' }, sky])).toEqual([
    ['general', ['sky']],
    ['uncategorized', ['sky', 'sky']],
  ]);
});
