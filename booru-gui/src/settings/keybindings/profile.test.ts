import { expect, it } from 'vitest';
import { conflict, wheelMode, swapWheel } from './profile';
import { activate, actions } from '../../actions/registry';
import { resolveKey } from '../../actions/keyboard';
it('rejects overlapping contexts and accepts disjoint ones', () => {
  expect(conflict({})).toBeUndefined();
  expect(conflict({ 'viewer.exit': ['Tab'] })).toContain('video.toggleControls');
  expect(conflict({ 'feed.next': ['F11'] })).toContain('window.toggleFullscreen');
  expect(conflict({ 'viewer.exit': ['b'] })).toContain('viewer.bookmark');
  expect(actions.length).toBeGreaterThan(60);
});
it('switches shortcuts and restores inherited wheel assignments', () => {
  const e = {
    key: 'j',
    ctrlKey: false,
    altKey: false,
    shiftKey: false,
    metaKey: false,
    isComposing: false,
    repeat: false,
    defaultPrevented: false,
  };
  activate({ 'feed.next': ['j'] });
  expect(resolveKey(e, false, 'feed')).toBe('feed.next');
  activate({});
  expect(resolveKey(e, false, 'feed')).toBeUndefined();
  expect(wheelMode(swapWheel({}, true))).toBe(true);
  expect(wheelMode({ 'viewer.next': [] })).toBe(null);
  expect(wheelMode(swapWheel(swapWheel({}, true), false))).toBe(false);
});
it('protects input, disallows system shortcuts and unmatched gestures', async () => {
  const { supported } = await import('./profile');
  expect(supported('tags.submit', 'a')).toBe(false);
  expect(supported('feed.next', 'Alt+F4')).toBe(false);
  expect(supported('feed.view', 'MiddleClick')).toBe(false);
  expect(supported('feed.view', 'DoubleClick')).toBe(true);
  expect(supported('tags.include', 'Alt+Click')).toBe(true);
  expect(supported('viewer.previous', 'WheelUp')).toBe(true);
  expect(supported('viewer.original', 'Shift++')).toBe(false);
});
it('preserves a way out of the embedded viewer', () => {
  expect(conflict({ 'viewer.exit': [] })).toBeUndefined();
  expect(conflict({ 'viewer.exit': [], 'viewer.menu': [] })).toBeDefined();
});
