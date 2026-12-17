import { describe, expect, it } from 'vitest';
import { resolveKey } from './keyboard';
import { fullscreen, indexBindings } from './registry';

const key = {
  key: 'F11',
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  metaKey: false,
  repeat: false,
  isComposing: false,
  defaultPrevented: false,
};

describe('global fullscreen binding', () => {
  it('works in the shell and while editing', () => {
    expect(resolveKey(key, false)).toBe('window.toggleFullscreen');
    expect(resolveKey(key, true)).toBe('window.toggleFullscreen');
    expect(resolveKey({ ...key, key: 'a' }, true)).toBeUndefined();
  });

  it.each([
    'ctrlKey',
    'altKey',
    'shiftKey',
    'metaKey',
    'repeat',
    'isComposing',
    'defaultPrevented',
  ])('ignores %s', (flag) => expect(resolveKey({ ...key, [flag]: true }, false)).toBeUndefined());

  it('rejects conflicting default shortcuts', () => {
    expect(() => indexBindings([fullscreen, { ...fullscreen, id: 'other' }])).toThrow(/F11/);
  });
});

it('resolves suggestion actions only in the tag field', () => {
  expect(resolveKey({ ...key, key: 'ArrowDown' }, true, 'tags')).toBe('tags.next');
  expect(resolveKey({ ...key, key: 'ArrowDown' }, true)).toBeUndefined();
  expect(resolveKey({ ...key, key: 'Tab', isComposing: true }, true, 'tags')).toBeUndefined();
  expect(resolveKey({ ...key, key: 'Enter' }, true, 'tags')).toBe('tags.submit');
});
