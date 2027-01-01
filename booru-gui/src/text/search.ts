import { t } from './catalog';
import { BridgeFailure } from '../bridge/client';
import type { Rating, Site } from '../bridge/types';
import { bridgeErrors } from './bridge';

export const sites: Record<Site, string> = {
  get 'yande.re'() {
    return t('search.yande.re');
  },
  get danbooru() {
    return t('search.danbooru');
  },
  get gelbooru() {
    return t('search.gelbooru');
  },
};
export const labels: Record<Rating, string> = {
  get safe() {
    return t('search.safe');
  },
  get general() {
    return t('search.general');
  },
  get sensitive() {
    return t('search.sensitive');
  },
  get questionable() {
    return t('search.questionable');
  },
  get explicit() {
    return t('search.explicit');
  },
};
export const text = {
  get site() {
    return t('search.site');
  },
  get commands() {
    return t('search.commands');
  },
  get account() {
    return t('search.account');
  },
  get userId() {
    return t('search.userId');
  },
  get apiKey() {
    return t('search.apiKey');
  },
  get accountHint() {
    return t('search.accountHint');
  },
  get saveAccount() {
    return t('search.saveAccount');
  },
  get verifying() {
    return t('search.verifying');
  },
  get cancel() {
    return t('search.cancel');
  },
  get ratings() {
    return t('search.ratings');
  },
  get defaults() {
    return t('search.defaults');
  },
  get tags() {
    return t('search.tags');
  },
  get placeholder() {
    return t('search.placeholder');
  },
  get suggestions() {
    return t('search.suggestions');
  },
  get hint() {
    return t('search.hint');
  },
  get empty() {
    return t('search.empty');
  },
  get none() {
    return t('search.none');
  },
  get loading() {
    return t('search.loading');
  },
  get end() {
    return t('search.end');
  },
  get retry() {
    return t('search.retry');
  },
  get more() {
    return t('search.more');
  },
  skipped: (n: number) => t('search.skipped', { count: n }),
  count: (n: number) => t('search.count', { count: n }),
  get missing() {
    return t('search.missing');
  },
  get broken() {
    return t('search.broken');
  },
  get cache() {
    return t('search.cache');
  },
  get results() {
    return t('search.results');
  },
  get video() {
    return t('search.video');
  },
  post: (n: string, r: Rating, video = false) =>
    t(video ? 'search.videoPost' : 'search.post', { number: n, rating: labels[r] }),
  get fullscreen() {
    return t('search.fullscreen');
  },
  get noNew() {
    return t('search.noNew');
  },
  get nextFailed() {
    return t('search.nextFailed');
  },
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
