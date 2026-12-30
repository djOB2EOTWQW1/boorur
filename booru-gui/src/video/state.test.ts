import { it, expect } from 'vitest';
import { automatic, canToggleExternalPlayer, clip } from './state';
import { lookup } from '../actions/registry';
import type { Preferences } from '../bridge/types';
const prefs = {
  video: [false, true, true],
  animation: [true, false, true],
  external: false,
} as Preferences['playback'];
it('never guesses unknown media or automatically spawns another process', () => {
  expect(automatic(null, prefs, false)).toBe(false);
  expect(automatic('video', prefs, false)).toBe(true);
  expect(automatic('video', prefs, true)).toBe(false);
  expect(automatic('animation', prefs, true)).toBe(true);
  expect(automatic('video', { ...prefs, external: true }, false)).toBe(false);
});
it('clips to the visible card portion', () => {
  expect(
    clip(
      { left: -2, top: 15, right: 110, bottom: 90 },
      { left: 0, top: 30, right: 100, bottom: 75 },
      100,
      true,
    ),
  ).toEqual({ x: 0, y: 30, width: 100, height: 45, viewport: 100, feed: true });
});
it('keeps video shortcuts local', () => {
  for (const key of [
    ' ',
    'Tab',
    'Shift+ArrowLeft',
    'Shift+ArrowRight',
    'ArrowUp',
    'ArrowDown',
    'm',
    '[',
    ']',
    'Backspace',
  ])
    expect(lookup(key, 'video')?.id).toMatch(/^video\./);
  expect(lookup('Tab', 'tags')?.id).toBe('tags.accept');
  expect(lookup('ArrowLeft', 'viewer')?.id).toBe('viewer.previous');
});

it('allows switching off a saved external player when mpv is missing', () => {
  expect(canToggleExternalPlayer('available', false)).toBe(true);
  expect(canToggleExternalPlayer('missing_external_mpv', true)).toBe(true);
  expect(canToggleExternalPlayer('missing_external_mpv', false)).toBe(false);
  expect(canToggleExternalPlayer('unsupported_platform', true)).toBe(false);
});
