import type { Language } from '../language';

export const current = $state<{ language: Language }>({ language: 'fr' });
export function useLanguage(language: Language) {
  current.language = language;
  if (typeof document !== 'undefined') document.documentElement.lang = language;
}

export const locale = () => current.language;
export const decimal = (value: string) =>
  value.replace('.', new Intl.NumberFormat(locale()).format(1.1).charAt(1));
