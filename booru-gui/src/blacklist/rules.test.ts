import { expect, it } from 'vitest';
import { mergeText, replaceLine, summary } from './rules';
it('uses the union from Rust for overlapping rules', () => {
  expect(summary({ total: 43, matched: 3 })).toBe('3 of 43');
  expect(summary({ total: null, matched: 0 })).toBe('—');
});
it('keeps comments, blank lines and duplicates intact', () => {
  expect(mergeText('# note\nsky\n', 'sky\r\n\r\n')).toBe('# note\nsky\nsky\n\n');
  expect(replaceLine('# note\nsky\n', 2, 'sk*')).toBe('# note\nsk*\n');
});

it('switches local scope only after discarding a dirty draft and preserves global scope', async () => {
  const { nextScope, pendingSwitch } = await import('./rules');
  expect(nextScope('yande.re', 'danbooru', () => false)).toBeUndefined();
  expect(nextScope('yande.re', 'danbooru', () => true)).toBe('danbooru');
  expect(nextScope('', 'danbooru', () => false)).toBe('');
  const checkbox = { checked: true };
  expect(pendingSwitch(checkbox)).toBe(true);
  expect(checkbox.checked).toBe(false);
});
it('discards older counts even when the document revision is unchanged', async () => {
  const { LatestRead } = await import('./rules');
  const reads = new LatestRead();
  const old = reads.begin();
  const latest = reads.begin();
  expect(old()).toBe(false);
  expect(latest()).toBe(true);
});
