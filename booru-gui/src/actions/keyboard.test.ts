import { describe, expect, it } from 'vitest';
import { resolveKey, SoloAlt } from './keyboard';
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

it('separates arrows for the feed and divider', () => {
  const left = { ...key, key: 'ArrowLeft' };
  expect(resolveKey(left, false, 'feed')).toBe('feed.previous');
  expect(resolveKey(left, false, 'divider')).toBe('panel.widen');
  expect(resolveKey(left, false, 'modal')).toBeUndefined();
});

it('preserves Tab navigation when there is no action to run', () => {
  const tab = { ...key, key: 'Tab' };
  expect(resolveKey(tab, true, 'tags', () => false)).toBeUndefined();
  expect(resolveKey(tab, true, 'tags')).toBe('tags.accept');
  expect(resolveKey(tab, false, 'video')).toBe('video.toggleControls');
  expect(resolveKey(tab, true, 'video')).toBeUndefined();
});

it('resolves menu Escape separately from panel dismissal and keeps F11 global', () => {
  const escape = { ...key, key: 'Escape' };
  expect(resolveKey(escape, false, 'menu')).toBe('menu.dismiss');
  expect(resolveKey(escape, false, 'panel')).toBe('panel.dismiss');
  expect(resolveKey(key, true, 'modal')).toBe('window.toggleFullscreen');
});

it('treats a shifted plus as a printable key and preserves editing', () => {
  const plus = { ...key, key: '+', shiftKey: true };
  expect(resolveKey(plus, false, 'feed')).toBe('feed.scaleUp');
  expect(resolveKey(plus, true, 'feed')).toBeUndefined();
});

it('matches only a solo Alt release outside editing or a modal', () => {
  const alt = new SoloAlt();
  const down = { ...key, key: 'Alt', altKey: true };
  const up = { ...down, altKey: false };
  alt.keydown(down);
  alt.keydown({ ...down, repeat: true });
  expect(alt.keyup(up, false, false)).toBe('menu.toggle');
  alt.keydown(down);
  alt.keydown({ ...down, key: 'a' });
  expect(alt.keyup(up, false, false)).toBeUndefined();
  alt.keydown(down);
  expect(alt.keyup(up, false, true)).toBeUndefined();
});
it('routes tab commands while typing without intercepting text', () => {
  expect(resolveKey({ ...key, key: 'N', ctrlKey: true, shiftKey: true }, true)).toBeUndefined();
  for (const [letter, shift, id] of [
    ['w', false, 'close'],
    ['Tab', false, 'next'],
    ['t', false, 'new'],
    ['T', true, 'reopen'],
  ] as const) {
    expect(resolveKey({ ...key, key: letter, ctrlKey: true, shiftKey: shift }, true)).toBe(
      'tab.' + id,
    );
  }
});
it('reserves B for explicit bookmark confirmation outside editors', () => {
  expect(resolveKey({ ...key, key: 'b' }, false, 'feed')).toBe('post.bookmark');
  expect(resolveKey({ ...key, key: 'b' }, true, 'feed')).toBeUndefined();
});
it('leaves AltGr text and global commands out of suggestion navigation', async () => {
  const { activate } = await import('./registry');
  activate({ 'tab.new': ['Ctrl+Alt+q'] });
  try {
    expect(
      resolveKey(
        {
          ...key,
          key: 'q',
          ctrlKey: true,
          altKey: true,
          getModifierState: () => true,
        },
        true,
      ),
    ).toBeUndefined();
  } finally {
    activate({});
  }
});
