// The texts of the home page: the only ones that exist in two languages.
import type { Language } from '../language';
import en from './en.json';
// The page of an invitation is built without these texts: see
// `vite.invite.config.js`.
import fr from './fr.json';
import { format, unbroken, type MessageKey } from './index';

export type HomeKey = Extract<MessageKey, `site.${string}`>;

export type HomeText = (key: HomeKey, values?: Record<string, string | number>) => string;

export function homeText(language: Language): HomeText {
  return (key, values) =>
    format(language === 'fr' ? unbroken(fr[key]) : (en as Record<HomeKey, string>)[key], values);
}
