import { it, expect } from 'vitest';
import { defaults, move, visible } from './layout';
it('preserves Settings and the approved section order without editing the image menu', () => {
  expect(defaults.sections).toEqual([
    'file',
    'edit',
    'view',
    'submit',
    'tabs',
    'bookmarks',
    'tools',
    'help',
  ]);
  expect(visible({}, 'toolbar')).toEqual(['settings', 'hidden', 'media', 'library', 'search']);
  expect(move(defaults.toolbar!, 2, -1)).toEqual([
    'settings',
    'media',
    'hidden',
    'library',
    'search',
  ]);
  expect(visible({ toolbar: [] }, 'toolbar')).toEqual(['settings']);
  expect(visible({}, 'image')).toEqual([]);
});
