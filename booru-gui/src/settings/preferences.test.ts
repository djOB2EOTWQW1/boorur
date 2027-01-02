import { expect, it } from 'vitest';
import type { Preferences } from '../bridge/types';
import { setLanguage } from '../text/locale.svelte';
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
  expect(findSettings('keybindings')).toEqual(['keybindings']);
  expect(findSettings('API key')).toContain('sites');
  expect(findSettings('Verify and save')).toEqual(['sites']);
  expect(findSettings('Use inherited ratings')).toEqual(['sites']);
  expect(findSettings('Open Welcome')).toEqual(['general']);
  expect(findSettings('Forever')).toEqual(['privacy']);
});

it('identifies history changes that reduce retention', () => {
  expect(historyPrunes('days_30', 'days_7')).toBe(true);
  expect(historyPrunes('session', 'never')).toBe(true);
  expect(historyPrunes('session', 'days_30')).toBe(false);
});
it('makes download quality and path components discoverable', () => {
  expect(findSettings('Sample filename')).toEqual(['downloads']);
  expect(findSettings('Download folder')).toEqual(['general', 'downloads', 'storage']);
});
it('locates automatic original downloads in Bookmarks', () => {
  expect(findSettings('adding a bookmark')).toEqual(['bookmarks']);
});
it('locates viewer quality and wheel controls', () => {
  expect(findSettings('on demand wheel')).toEqual(['viewer']);
});
it('locates the diagnostics tab and its metrics', () => {
  expect(findSettings('diagnostics RAM')).toEqual(['logs']);
});
it('locates maintenance, privacy, search and project controls', () => {
  for (const [query, target] of [
    ['backup', 'storage'],
    ['cache limit', 'storage'],
    ['search history', 'privacy'],
    ['suggestions', 'search'],
    ['GitHub', 'about'],
    ['export settings', 'general'],
  ])
    expect(findSettings(query!)).toContain(target);
});
it('locates theme and profile commands', () => {
  expect(findSettings('Create theme')).toContain('appearance');
  for (const query of ['New profile', 'Reset profile', 'Add shortcut'])
    expect(findSettings(query)).toContain('keybindings');
});

it('searches current settings labels after a language change', () => {
  setLanguage('ru');
  try {
    expect(findSettings('аккаунт gelbooru')).toEqual(['sites']);
    expect(findSettings('русский')).toEqual(['general']);
    expect(findSettings('история поиска')).toEqual(['privacy']);
  } finally {
    setLanguage('en');
  }
  expect(findSettings('gelbooru account')).toEqual(['sites']);
});
