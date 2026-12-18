import { BridgeFailure } from '../bridge/client';
import type { Rating, Site } from '../bridge/types';
import { bridgeErrors } from './bridge';

export const sites: Record<Site, string> = {
  'yande.re': 'yande.re',
  danbooru: 'Danbooru',
  gelbooru: 'Gelbooru',
};
export const labels: Record<Rating, string> = {
  safe: 'Safe',
  general: 'General',
  sensitive: 'Sensitive',
  questionable: 'Questionable',
  explicit: 'Explicit',
};
export const text = {
  site: 'Site',
  account: 'Gelbooru account',
  userId: 'User ID',
  apiKey: 'API key',
  accountHint:
    'Find both values in Gelbooru’s Account Options under API Access Credentials. They will be checked with Gelbooru and saved in your system keyring.',
  saveAccount: 'Verify and save',
  verifying: 'Verifying…',
  cancel: 'Cancel',
  ratings: 'Ratings',
  defaults: 'Reset',
  tags: 'Tags',
  placeholder: 'Search tags…',
  suggestions: 'Tag suggestions',
  hint: 'Separate tags with spaces',
  empty: 'No posts found.',
  none: 'Select a rating to see posts.',
  loading: 'Loading…',
  end: 'End of results',
  retry: 'Retry',
  more: 'Load more',
  skipped: (n: number) => `${n} skipped`,
  count: (n: number) => `${n} ${n === 1 ? 'post' : 'posts'}`,
  missing: 'No preview',
  broken: 'Preview unavailable',
  cache: 'Preview cache unavailable',
  results: 'Search results',
  post: (n: string, r: Rating) => `Post #${n} · ${labels[r]}`,
  fullscreen: 'Fullscreen',
  noNew: 'No new matches on this page.',
};
export function describe(error: unknown) {
  if (!(error instanceof BridgeFailure)) return bridgeErrors.unavailable;
  const detail = error.detail;
  if (detail.code === 'limit_exceeded') return `${error.message} Maximum: ${detail.maximum}.`;
  if (detail.code === 'rate_limited' && detail.retry_after_ms)
    return `${error.message} Retry in ${Math.ceil(detail.retry_after_ms / 1000)} s.`;
  return error.message;
}
