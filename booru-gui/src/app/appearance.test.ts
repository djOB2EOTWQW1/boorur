import { expect, it } from 'vitest';
import { appearanceScale } from './appearance';

it('keeps interface scaling independent and rejects invalid values', () => {
  expect(appearanceScale()).toBe(1);
  expect(appearanceScale(1.25)).toBe(1.25);
  expect(appearanceScale(Number.NaN)).toBe(1);
  expect(appearanceScale(0)).toBe(1);
});
