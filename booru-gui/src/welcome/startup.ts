import type { Preferences, Site } from '../bridge/types';

export type StartupDecision =
  { screen: 'welcome' } | { screen: 'search'; site: Site; fresh: boolean };

export function decideStartup(preferences: Preferences): StartupDecision {
  if (!preferences.welcome_completed) return { screen: 'welcome' };
  return {
    screen: 'search',
    site: preferences.default_site,
    fresh: preferences.startup === 'fresh_feed',
  };
}

export async function submitWelcome(
  save: () => Promise<Preferences>,
  start: (decision: StartupDecision) => void,
) {
  const saved = await save();
  start(decideStartup(saved));
}
