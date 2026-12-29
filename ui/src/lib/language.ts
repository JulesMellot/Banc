// The language of the browser. The choice is the only thing that the page of
// the invitations ever keeps in the browser.

import languages from './i18n/languages.json';
export type Language = keyof typeof languages;
export const LANGUAGES = Object.keys(languages) as Language[];
export const languageName = (code: Language) => languages[code].name;

const KEY = 'banc-language';

const known = (text: string | null | undefined): Language | undefined =>
  LANGUAGES.find((one) => one === text);

/** The choice, or the first language of the browser that the page has, or French. */
export function languageOf(kept: string | null, preferred: readonly string[]): Language {
  const spoken = preferred.map((tag) => known(tag.toLowerCase().split('-')[0]));
  return (
    known(kept?.toLowerCase().split('-')[0]) ?? spoken.find((one) => one !== undefined) ?? 'fr'
  );
}

export function readLanguage(): Language {
  let kept: string | null = null;
  try {
    kept = localStorage.getItem(KEY);
  } catch {
    // Refused by the browser: the page goes on without.
  }
  return languageOf(kept, navigator.languages);
}

export function keepLanguage(language: Language) {
  try {
    localStorage.setItem(KEY, language);
  } catch {
    // The choice lasts as long as the page.
  }
}
