import type { Language } from '../bridge/types';

export const languageNames: Record<Language, string> = {
  en: 'English',
  ru: 'Русский',
};

let language = $state<Language>('en');

export function currentLanguage() {
  return language;
}

export function setLanguage(next: Language) {
  language = next;
  if (typeof document !== 'undefined') document.documentElement.lang = next;
}
