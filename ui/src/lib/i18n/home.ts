// The texts of the home page.
import type { Language } from '../language';
import { format, unbroken, type MessageKey } from './index';

// A separate chunk from the invitation, even though both read the same files.
const home = import.meta.glob<Record<HomeKey, string>>(['./*.json', '!./languages.json'], {
  eager: true,
  import: 'default',
});

export type HomeKey = Extract<MessageKey, `site.${string}`>;

export type HomeText = (key: HomeKey, values?: Record<string, string | number>) => string;

export function homeText(language: Language): HomeText {
  return (key, values) =>
    format(unbroken(home[`./${language}.json`]![key], language), values, language);
}
