import { t } from './catalog';
import { BridgeFailure } from '../bridge/client';
import type { Rating, Site } from '../bridge/types';
import { bridgeErrors } from './bridge';

export const sites: Record<Site, string> = {
  'yande.re': t('search.yande.re'),
  danbooru: t('search.danbooru'),
  gelbooru: t('search.gelbooru'),
};
export const labels: Record<Rating, string> = {
  safe: t('search.safe'),
  general: t('search.general'),
  sensitive: t('search.sensitive'),
  questionable: t('search.questionable'),
  explicit: t('search.explicit'),
};
export const text = {
  site: t('search.site'),
  commands: t('search.commands'),
  account: t('search.account'),
  userId: t('search.userId'),
  apiKey: t('search.apiKey'),
  accountHint: t('search.accountHint'),
  saveAccount: t('search.saveAccount'),
  verifying: t('search.verifying'),
  cancel: t('search.cancel'),
  ratings: t('search.ratings'),
  defaults: t('search.defaults'),
  tags: t('search.tags'),
  placeholder: t('search.placeholder'),
  suggestions: t('search.suggestions'),
  hint: t('search.hint'),
  empty: t('search.empty'),
  none: t('search.none'),
  loading: t('search.loading'),
  end: t('search.end'),
  retry: t('search.retry'),
  more: t('search.more'),
  skipped: (n: number) => t('search.skipped', { count: n }),
  count: (n: number) => t('search.count', { count: n }),
  missing: t('search.missing'),
  broken: t('search.broken'),
  cache: t('search.cache'),
  results: t('search.results'),
  video: t('search.video'),
  post: (n: string, r: Rating, video = false) =>
    t(video ? 'search.videoPost' : 'search.post', { number: n, rating: labels[r] }),
  fullscreen: t('search.fullscreen'),
  noNew: t('search.noNew'),
  nextFailed: t('search.nextFailed'),
};
export function describe(error: unknown) {
  if (!(error instanceof BridgeFailure)) return bridgeErrors.unavailable;
  const detail = error.detail;
  if (detail.code === 'limit_exceeded')
    return t('search.limit', { message: error.message, maximum: detail.maximum });
  if (detail.code === 'rate_limited' && detail.retry_after_ms)
    return t('search.rateLimit', {
      message: error.message,
      seconds: Math.ceil(detail.retry_after_ms / 1000),
    });
  return error.message;
}
