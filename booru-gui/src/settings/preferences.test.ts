import { expect, it } from 'vitest';
import type { Preferences } from '../bridge/types';
import { acceptPreferences, findSettings, historyPrunes } from './preferences';

it('keeps the newest committed revision across window events and replies', () => {
  const snapshot = { revision: '9007199254740993', theme: 'B1' } as Preferences;
  expect(
    acceptPreferences(snapshot, { ...snapshot, revision: '9007199254740992', theme: 'A1' }),
  ).toBe(snapshot);
  expect(acceptPreferences(undefined, snapshot)).toBe(snapshot);
});

it('searches settings across sections by all query words', () => {
  expect(findSettings('interface scale')).toEqual(['general', 'appearance']);
  expect(findSettings('gelbooru account')).toEqual(['sites']);
  expect(findSettings('search history')).toEqual(['privacy']);
  expect(findSettings('keybindings')).toEqual([]);
});

it('identifies history changes that reduce retention', () => {
  expect(historyPrunes('days_30', 'days_7')).toBe(true);
  expect(historyPrunes('session', 'never')).toBe(true);
  expect(historyPrunes('session', 'days_30')).toBe(false);
});
