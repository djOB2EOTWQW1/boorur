import { it, expect } from 'vitest';
import { base, valid, properties } from './theme';
it('keeps focus and categories readable, rejects CSS and external resources', () => {
  for (const theme of ['A1', 'B1'] as const) {
    const skin = base(theme);
    expect(valid(skin)).toBe(true);
    expect(properties(skin)['--tag-meta']).toBe('#c6b4ef');
    for (const color of ['url(https://invalid)', 'red;', 'var(--error)', skin.colors[0]!]) {
      skin.colors[5] = color;
      expect(valid(skin)).toBe(false);
    }
  }
});
