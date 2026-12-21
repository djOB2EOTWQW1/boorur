import { t } from './catalog';
import type { HistoryPolicy, Startup, Theme } from '../bridge/types';

export const sectionText = {
  general: {
    label: t('settings.section.general'),
    terms:
      'English language default site startup fresh feed empty search welcome interface scale theme download folder browse',
  },
  appearance: {
    label: t('settings.section.appearance'),
    terms: 'A1 warm B1 graphite theme interface scale color transitions motion reset',
  },
  sites: {
    label: t('settings.section.sites'),
    terms:
      'yande.re Danbooru Gelbooru account ratings safe general sensitive questionable explicit current tab',
  },
  privacy: { label: 'Privacy', terms: 'search history retention clear recent searches' },
} as const;

export const settingsText = {
  title: t('settings.title'),
  search: t('settings.search'),
  noMatches: t('settings.noMatches'),
  welcome: t('settings.welcome'),
  customize: t('settings.customize'),
  getStarted: t('settings.getStarted'),
  english: t('settings.english'),
  language: t('settings.language'),
  defaultSite: t('settings.defaultSite'),
  startup: t('settings.startup'),
  openWelcome: t('settings.openWelcome'),
  scale: t('settings.scale'),
  theme: t('settings.theme'),
  transitions: t('settings.transitions'),
  folder: t('settings.folder'),
  browse: t('settings.browse'),
  history: t('settings.history'),
  historyUnavailable: t('settings.historyUnavailable'),
  clearHistory: t('settings.clearHistory'),
  historyCleared: t('settings.historyCleared'),
  confirmHistory: t('settings.confirmHistory'),
  confirmClear: t('settings.confirmClear'),
  confirmReset: t('settings.confirmReset'),
  reset: t('settings.reset'),
  useSite: t('settings.useSite'),
  currentSite: t('settings.currentSite'),
  accountSaved: t('settings.accountSaved'),
  accountRequired: t('settings.accountRequired'),
  inherits: t('settings.inherits'),
  ratings: t('settings.ratings'),
  noRatings: t('settings.noRatings'),
  cancel: t('settings.cancel'),
  confirm: t('settings.confirm'),
  loading: t('settings.loading'),
  retry: t('settings.retry'),
  startupPending: t('settings.startupPending'),
};

export const themeNames: Record<Theme, string> = {
  A1: t('settings.theme.A1'),
  B1: t('settings.theme.B1'),
};
export const startupNames: Record<Startup, string> = {
  fresh_feed: t('settings.startup.fresh_feed'),
  empty: t('settings.startup.empty'),
  restore_session: t('settings.startup.restore_session'),
  bookmarks: t('settings.startup.bookmarks'),
};
export const historyNames: Record<HistoryPolicy, string> = {
  never: t('settings.history.never'),
  session: t('settings.history.session'),
  days_7: t('settings.history.days_7'),
  days_30: t('settings.history.days_30'),
  days_90: t('settings.history.days_90'),
  forever: t('settings.history.forever'),
};
