import { logText, otherText, storageText } from './maintenance';
import { t } from './catalog';
import type { HistoryPolicy, Startup, Theme } from '../bridge/types';

export const sectionText = {
  get general() {
    return t('settings.section.general');
  },
  get appearance() {
    return t('settings.section.appearance');
  },
  get sites() {
    return t('settings.section.sites');
  },
  get search() {
    return otherText.search;
  },
  get blacklist() {
    return t('blacklist');
  },
  get downloads() {
    return t('downloads.downloads');
  },
  get bookmarks() {
    return t('settings.startup.bookmarks');
  },
  get viewer() {
    return t('viewerTitle');
  },
  get storage() {
    return storageText.storage;
  },
  get keybindings() {
    return t('keybindings');
  },
  get privacy() {
    return t('settings.section.privacy');
  },
  get logs() {
    return logText.logs;
  },
  get about() {
    return otherText.about;
  },
} as const;

export const settingsText = {
  get idle() {
    return t('idle');
  },
  get memory() {
    return t('memory');
  },
  get memoryMetric() {
    return t('unloadMemoryMetric');
  },
  get title() {
    return t('settings.title');
  },
  get search() {
    return t('settings.search');
  },
  get noMatches() {
    return t('settings.noMatches');
  },
  get welcome() {
    return t('settings.welcome');
  },
  get customize() {
    return t('settings.customize');
  },
  get getStarted() {
    return t('settings.getStarted');
  },
  get language() {
    return t('settings.language');
  },
  get defaultSite() {
    return t('settings.defaultSite');
  },
  get startup() {
    return t('settings.startup');
  },
  get openWelcome() {
    return t('settings.openWelcome');
  },
  get scale() {
    return t('settings.scale');
  },
  get theme() {
    return t('settings.theme');
  },
  get transitions() {
    return t('settings.transitions');
  },
  get folder() {
    return t('settings.folder');
  },
  get browse() {
    return t('settings.browse');
  },
  get history() {
    return t('settings.history');
  },
  get historyUnavailable() {
    return t('settings.historyUnavailable');
  },
  get clearHistory() {
    return t('settings.clearHistory');
  },
  get historyCleared() {
    return t('settings.historyCleared');
  },
  get confirmHistory() {
    return t('settings.confirmHistory');
  },
  get confirmClear() {
    return t('settings.confirmClear');
  },
  get confirmReset() {
    return t('settings.confirmReset');
  },
  get reset() {
    return t('settings.reset');
  },
  get useSite() {
    return t('settings.useSite');
  },
  get currentSite() {
    return t('settings.currentSite');
  },
  get accountSaved() {
    return t('settings.accountSaved');
  },
  get accountRequired() {
    return t('settings.accountRequired');
  },
  get inherits() {
    return t('settings.inherits');
  },
  get ratings() {
    return t('settings.ratings');
  },
  get noRatings() {
    return t('settings.noRatings');
  },
  get cancel() {
    return t('settings.cancel');
  },
  get confirm() {
    return t('settings.confirm');
  },
  get loading() {
    return t('settings.loading');
  },
  get retry() {
    return t('settings.retry');
  },
};

export const themeNames: Record<Theme, string> = {
  get A1() {
    return t('settings.theme.A1');
  },
  get B1() {
    return t('settings.theme.B1');
  },
};
export const startupNames: Record<Startup, string> = {
  get fresh_feed() {
    return t('settings.startup.fresh_feed');
  },
  get empty() {
    return t('settings.startup.empty');
  },
  get restore_session() {
    return t('settings.startup.restore_session');
  },
  get bookmarks() {
    return t('settings.startup.bookmarks');
  },
};
export const historyNames: Record<HistoryPolicy, string> = {
  get never() {
    return t('settings.history.never');
  },
  get session() {
    return t('settings.history.session');
  },
  get days_7() {
    return t('settings.history.days_7');
  },
  get days_30() {
    return t('settings.history.days_30');
  },
  get days_90() {
    return t('settings.history.days_90');
  },
  get forever() {
    return t('settings.history.forever');
  },
};
