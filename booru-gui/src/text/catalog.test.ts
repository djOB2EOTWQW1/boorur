import { expect, it } from 'vitest';
import { actions } from '../actions/registry';
import { createCatalog, english } from './catalog';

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
