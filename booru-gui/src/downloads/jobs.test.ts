import { expect, it } from 'vitest';
import type { Job } from '../bridge/types';
import { active, action, forPost, percent, size } from './jobs';

const running: Job = {
  quality: 'original',
  job_id: '1',
  post: { site: 'yande.re', number: '9' },
  attempt: 1,
  state: { status: 'running' },
  bytes_written: '18446744073709551614',
  total_bytes: '18446744073709551615',
  saved_file: null,
};
it('never rounds up an unfinished u64 or invents a length', () => {
  expect(percent(running)).toBe(99);
  expect(percent({ ...running, total_bytes: null })).toBeUndefined();
  expect(percent({ ...running, total_bytes: '0' })).toBeUndefined();
  expect(size('1536')).toBe('1.5 KiB');
});
it('finds an active earlier retry across sites and previous terminal attempts', () => {
  const other = { ...running, post: { ...running.post, site: 'danbooru' as const } };
  const cancelled: Job = { ...running, state: { status: 'cancelled' }, job_id: '2' };
  expect(forPost([running, cancelled, other], running.post)).toEqual(running);
  expect(forPost([cancelled, other], running.post)).toEqual(cancelled);
  expect(active(cancelled)).toBe(false);
});
it('uses metadata recovery for an already published file including after cancellation', () => {
  const saved_file = { path: '/example.webp', bytes_written: '1' };
  const cancelled: Job = { ...running, saved_file, state: { status: 'cancelled' } };
  expect(action(cancelled)).toBe('retryMetadata');
  expect(action({ ...running, state: { status: 'failed', error: { code: 'file_failed' } } })).toBe(
    'retry',
  );
  expect(action({ ...running, state: { status: 'cancelling' } })).toBeUndefined();
  expect(action({ ...running, state: { status: 'waiting_retry', retry_after_ms: 4000 } })).toBe(
    'cancel',
  );
});

import { rendition, submit } from './jobs';
import { BridgeFailure } from '../bridge/client';

it('selects separate samples without requiring an original and falls back only on missing links', () => {
  expect(rendition({ has_sample: true, has_original: false }, 'sample')).toBe('sample');
  expect(rendition({ has_sample: true, has_original: false }, 'original')).toBeUndefined();
  expect(rendition({ has_sample: false, has_original: true }, 'sample')).toBe('original');
  expect(rendition({ has_sample: false, has_original: false }, 'sample')).toBeUndefined();
});
it('requests a permanent destination only for a missing directory and respects native cancellation', async () => {
  const choices: boolean[] = [];
  const api = {
    enqueue: async () => {
      throw new BridgeFailure({ code: 'directory_required' });
    },
    saveAs: async (_: string, permanent: boolean) => {
      choices.push(permanent);
      return null;
    },
  };
  expect(await submit(api, 'selection')).toBeNull();
  expect(await submit(api, 'selection', 'once')).toBeNull();
  expect(choices).toEqual([true, false]);
});

import { needsFolder } from './jobs';
it('offers a new destination for a failed system root until the user picks a permanent one', () => {
  const failed: Job = {
    ...running,
    state: { status: 'failed', error: { code: 'directory_required' } },
  };
  expect(needsFolder(failed, true)).toBe(true);
  expect(needsFolder(failed, false)).toBe(false);
  expect(needsFolder(running, true)).toBe(false);
});
