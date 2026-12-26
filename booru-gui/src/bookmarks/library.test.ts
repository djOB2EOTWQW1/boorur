import { expect, it } from 'vitest';
import { initialFolders, flatTree } from './library';
it('keeps existing links and deduplicates matching tag rules', () => {
  expect(initialFolders({ members: ['a', 'b'], suggested: ['b', 'c'] })).toEqual(['a', 'b', 'c']);
});
it('search keeps parent paths and original sibling order', () => {
  const items = ['a', 'b', 'c'].map((id, i) => ({
    name: id,
    id,
    parent: i ? 'a' : null,
    count: 0,
  }));
  expect(flatTree(items, 'c').map((f) => f.path)).toEqual(['a / c']);
  expect(flatTree(items, '').map((f) => f.id)).toEqual(['a', 'b', 'c']);
});
