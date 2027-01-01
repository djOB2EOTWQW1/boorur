import { expect, it } from 'vitest';
import { actions } from '../actions/registry';
import { createCatalog, english, type MessageKey } from './catalog';
import { russian } from './ru';

it('has English labels for every action', () => {
  for (const action of actions) {
    expect(english[action.label]).toBeTruthy();
  }
});

it('can substitute and pluralize with English fallback', () => {
  const format = createCatalog({ 'search.post': 'Result #{number} · {rating}' });
  expect(format('search.post', { number: '42', rating: 'Safe' })).toBe('Result #42 · Safe');
  expect(format('search.count', { count: 1 })).toBe('1 post');
  expect(format('search.count', { count: 2 })).toBe('2 posts');
});

it('supports long labels without changing technical values', () => {
  const format = createCatalog(undefined, true);
  expect(format('search.post', { number: '18446744073709551615', rating: 'Safe' })).toMatch(
    /18446744073709551615 · Safe/,
  );
  expect(format('toggleFullscreen').length).toBeGreaterThan(english.toggleFullscreen.length);
});

it('uses Russian plural forms without altering post identifiers or rating codes', () => {
  const format = createCatalog(russian, false, 'ru');
  for (const [count, text] of [
    [0, '0 постов'],
    [1, '1 пост'],
    [2, '2 поста'],
    [5, '5 постов'],
    [11, '11 постов'],
    [21, '21 пост'],
    [22, '22 поста'],
    [25, '25 постов'],
    [1.5, '1.5 поста'],
  ] as const) {
    expect(format('search.count', { count })).toBe(text);
  }
  expect(format('search.post', { number: '18446744073709551615', rating: 'Safe' })).toBe(
    'Пост №18446744073709551615 · Safe',
  );
  expect(createCatalog({}, false, 'ru')('search.count', { count: 21 })).toBe('21 posts');
});

it('preserves placeholders in the Russian catalog', () => {
  const placeholders = (text: string) => [...new Set(text.match(/\{[a-zA-Z]\w*\}/g) ?? [])].sort();

  for (const key of Object.keys(english) as MessageKey[]) {
    const source = english[key];
    const translation = russian[key];
    const translations =
      typeof translation === 'string' ? [translation] : Object.values(translation);
    const required = placeholders(typeof source === 'string' ? source : source.other);
    for (const text of translations) {
      // Singular English messages may spell out "1", but Russian one also covers 21, 31, …
      expect(placeholders(text), key).toEqual(required);
    }
  }
});
