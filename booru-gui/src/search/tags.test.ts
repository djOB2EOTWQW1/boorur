import { expect, it } from 'vitest';
import { complete, token, syntax } from './tags';
it('completes a negative token at the caret without replacing adjacent tags', () => {
  expect(token('x -sky z', 5).prefix).toBe('sk');
  expect(complete('x -sky z', 5, 'sky_blue', 'sk', 5)).toEqual({
    value: 'x -sky_blue z',
    caret: 12,
  });
  expect(complete('x -sky z', 5, 'sky_blue', 'sk', 6)).toBeUndefined();
  expect(complete('x -sky z', 5, 'sky_blue', 'st', 5)).toBeUndefined();
});
it('preserves whitespace and distinguishes incomplete operators from tags', () => {
  const source = 'sky  -rain order:score - rating: :)';
  const parts = syntax(source);
  expect(parts.map((p) => p.value).join('')).toBe(source);
  expect(parts.filter((p) => p.value.trim()).map((p) => p.kind)).toEqual([
    'tag',
    'negative',
    'service',
    'invalid',
    'invalid',
    'tag',
  ]);
});
