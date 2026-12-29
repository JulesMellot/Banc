// The language of the home page. The choice is the only thing that the page of
// the invitations ever keeps in the browser.

export const LANGUAGES = ['fr', 'en'] as const;
export type Language = (typeof LANGUAGES)[number];

const KEY = 'banc-language';

const known = (text: string | null | undefined): Language | undefined =>
  LANGUAGES.find((one) => one === text);

/** The choice, or the first language of the browser that the page has, or English. */
export function languageOf(kept: string | null, preferred: readonly string[]): Language {
  const spoken = preferred.map((tag) => known(tag.toLowerCase().split('-')[0]));
  return known(kept) ?? spoken.find((one) => one !== undefined) ?? 'en';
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
