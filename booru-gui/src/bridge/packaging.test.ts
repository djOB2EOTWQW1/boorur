import { expect, it } from 'vitest';
import { isDefaultSelection } from './packaging';

it('accepts the complete default policy received from the packaged core', () => {
  expect(isDefaultSelection([true, true, false, false, false])).toBe(true);
});

it('rejects missing ratings, extra access and malformed IPC responses', () => {
  for (const result of [
    [false, true, false, false, false],
    [true, true, true, false, false],
    [true, true, false, false, true],
    [true, true],
    [true, true, null, false, false],
    null,
  ]) {
    expect(isDefaultSelection(result)).toBe(false);
  }
});
