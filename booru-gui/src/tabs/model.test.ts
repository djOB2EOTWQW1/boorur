import { it, expect } from 'vitest';
import { Navigation } from './model';
it('keeps siblings in opening order and closes to parent then most recent', () => {
  const n = new Navigation();
  let keys = ['a', 'z'];
  n.visit('z');
  n.visit('a');
  for (const k of ['1', '2', '3']) keys = n.child(keys, 'a', k);
  expect(keys).toEqual(['a', '1', '2', '3', 'z']);
  n.visit('1');
  n.visit('2');
  expect(n.successor(keys, '2')).toBe('a');
  expect(n.successor(keys.slice(1), '2')).toBe('1');
  expect(n.next(keys, '2')).toBe('1');
  n.visit('1');
  expect(n.next(keys, '1')).toBe('a');
  n.end();
  expect(n.next(keys, '1')).toBe('2');
});
it('refreshes a held shortcut cycle after the tab set changes', () => {
  const n = new Navigation();
  n.visit('a');
  n.next(['a', 'b'], 'a');
  n.visit('c');
  expect(n.next(['a', 'b', 'c'], 'b')).toBe('c');
});
