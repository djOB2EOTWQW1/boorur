import { expect, it } from 'vitest';
import { resolvePointer, resolveWheel } from './pointer';

const plain = { ctrlKey: false, altKey: false, shiftKey: false, metaKey: false };
const click = { ...plain, button: 0, detail: 1 };

it('routes plain and modified clicks by context', () => {
  expect(resolvePointer(click, 'feed')).toBe('feed.select');
  expect(resolvePointer({ ...click, detail: 2 }, 'feed')).toBe('feed.view');
  expect(resolvePointer({ ...click, button: 2 }, 'tags')).toBe('tags.favorite');
  expect(resolvePointer({ ...click, ctrlKey: true }, 'tags')).toBe('tags.openBackground');
  expect(resolvePointer({ ...click, detail: 2 }, 'divider')).toBe('panel.reset');
  expect(resolvePointer({ ...click, button: 1 }, 'feed')).toBeUndefined();
});

it('keeps plain feed scrolling and routes viewer wheel separately', () => {
  const wheel = { ...plain, deltaY: 1, defaultPrevented: false };
  expect(resolveWheel(wheel, 'feed')).toBeUndefined();
  expect(resolveWheel({ ...wheel, ctrlKey: true }, 'feed')).toBe('feed.scaleDown');
  expect(resolveWheel(wheel, 'viewer')).toBe('viewer.zoomOut');
  expect(resolveWheel({ ...wheel, ctrlKey: true }, 'viewer')).toBe('viewer.next');
});
it('disables inherited panel actions together with feed gestures', async () => {
  const { activate } = await import('./registry');
  const { imageGesture } = await import('./pointer');
  activate({ 'feed.view': [], 'feed.menu': [] });
  try {
    expect(imageGesture({ ...click, detail: 2 })).toBeUndefined();
    expect(imageGesture({ ...click, button: 2 })).toBeUndefined();
  } finally {
    activate({});
  }
});
