import type { HistoryPolicy, Preferences } from '../bridge/types';
import { sectionText } from '../text/settings';

export type Section = keyof typeof sectionText;
export const sections = Object.keys(sectionText) as Section[];
export const interfaceScales = [75, 100, 125, 150] as const;

export function acceptPreferences(current: Preferences | undefined, incoming: Preferences) {
  return current && BigInt(current.revision) > BigInt(incoming.revision) ? current : incoming;
}

export function findSettings(query: string) {
  const words = query.toLowerCase().trim().split(/\s+/);
  return sections.filter((section) => {
    const { label, terms } = sectionText[section];
    const searchable = (label + ' ' + terms).toLowerCase();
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
