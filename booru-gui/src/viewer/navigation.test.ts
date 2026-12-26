import { expect, it } from 'vitest';
import { neighbor } from './navigation';
import { lookup } from '../actions/registry';
it('navigates by current selection without wrapping or reviving stale posts', () => {
  const posts = [{ selection: 'a' }, { selection: 'b' }];
  expect(neighbor(posts, 'a', 1)).toBe(posts[1]);
  expect(neighbor(posts, 'x', 1)).toBeUndefined();
  expect(neighbor(posts, 'b', 1)).toBeUndefined();
  expect(neighbor(posts, 'a', -1)).toBeUndefined();
});
it('keeps enter and wheel gestures contextual', () => {
  expect(lookup('Enter', 'feed')?.id).toBe('feed.view');
  expect(lookup('Enter', 'tags')?.id).toBe('tags.submit');
  expect(lookup('Ctrl+s', 'feed')?.id).toBe('post.download');
  expect(lookup('o', 'viewer')?.id).toBe('viewer.original');
});

it('rejects late messages for the same post reopened in place', async () => {
  const { ViewerRevision } = await import('./navigation');
  const v = new ViewerRevision();
  const old = v.open();
  const current = v.open();
  expect(v.isCurrent(old)).toBe(false);
  expect(v.isCurrent(current)).toBe(true);
  v.close();
  expect(v.isCurrent(current)).toBe(false);
});
