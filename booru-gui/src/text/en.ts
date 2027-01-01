import { t } from './catalog';
export const en = {
  get next() {
    return t('next');
  },
  get previous() {
    return t('previous');
  },
  get accept() {
    return t('accept');
  },
  get dismiss() {
    return t('dismiss');
  },
  get submit() {
    return t('submit');
  },
  get title() {
    return t('title');
  },
  get toggleFullscreen() {
    return t('toggleFullscreen');
  },
} as const;
