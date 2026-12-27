import { logText } from '../text/maintenance';
import { ui } from '../text/personalization';
import { t } from '../text/catalog';
import type { HistoryPolicy, Preferences } from '../bridge/types';
import {
  historyNames,
  sectionText,
  settingsText as text,
  startupNames,
  themeNames,
} from '../text/settings';
import { labels as ratings, sites, text as searchText } from '../text/search';

export type Section = keyof typeof sectionText;
export const sections = Object.keys(sectionText) as Section[];
export const interfaceScales = [75, 100, 125, 150] as const;

export function acceptPreferences(current: Preferences | undefined, incoming: Preferences) {
  return current && BigInt(current.revision) > BigInt(incoming.revision) ? current : incoming;
}

const searchLabels: Record<Section, readonly string[]> = {
  general: [
    text.language,
    text.english,
    text.defaultSite,
    text.startup,
    text.idle,
    text.memory,
    ...Object.values(startupNames),
    text.welcome,
    text.openWelcome,
    text.theme,
    text.scale,
    ...Object.values(themeNames),
    text.folder,
    text.browse,
  ],
  appearance: [
    ui.layout,
    ui.density,
    ui.scroll,
    ui.gap,
    ui.system,
    ...ui.colors,
    text.theme,
    ...Object.values(themeNames),
    ...Object.keys(themeNames),
    text.scale,
    text.transitions,
    text.reset,
  ],
  sites: [
    ...Object.values(sites),
    text.defaultSite,
    text.currentSite,
    text.useSite,
    searchText.account,
    searchText.userId,
    searchText.apiKey,
    searchText.accountHint,
    searchText.saveAccount,
    text.ratings,
    ...Object.values(ratings),
    text.inherits,
  ],
  blacklist: [
    t('ruleSearch'),
    t('ruleGlobal'),
    t('ruleImport'),
    t('ruleExport'),
    t('ruleReset'),
    t('ruleNew'),
    t('ruleSite'),
    t('ruleRestart'),
  ],
  downloads: [
    text.folder,
    text.browse,
    t('downloads.filename'),
    t('downloads.quality'),
    t('downloads.sample'),
    t('downloads.original'),
    t('downloads.scheme'),
    t('downloads.hint'),
  ],
  viewer: [
    t('playbackVideo'),
    t('playbackAnimation'),
    t('playbackExternal'),
    t('playbackCache'),
    t('playbackMinimize'),
    t('playbackVolume'),
    t('playbackRepeat'),
    t('playbackControls'),
    t('playbackRemember'),
    t('playbackMute'),
    t('viewerQuality'),
    t('viewerOnDemand'),
    t('viewerSampleFirst'),
    t('viewerOriginal'),
    t('viewerSwap'),
    t('viewerPin'),
  ],
  bookmarks: [t('bmAuto'), t('bmAutoHint')],
  keybindings: [t('keybindings'), ui.mouse],
  privacy: [text.history, ...Object.values(historyNames), text.clearHistory],
  logs: Object.values(logText),
};

export function findSettings(query: string) {
  const words = query.toLowerCase().trim().split(/\s+/);
  return sections.filter((section) => {
    const searchable = [sectionText[section], ...searchLabels[section]].join(' ').toLowerCase();
    return words.every((word) => searchable.includes(word));
  });
}

const days: Record<HistoryPolicy, number> = {
  never: 0,
  session: 1,
  days_7: 7,
  days_30: 30,
  days_90: 90,
  forever: Infinity,
};
export function historyPrunes(previous: HistoryPolicy, next: HistoryPolicy) {
  return days[next] < days[previous];
}
