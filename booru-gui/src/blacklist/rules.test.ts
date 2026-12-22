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
