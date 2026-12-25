// All visible interface text is in `fr.json`.
// A component never contains hard-coded text: it calls `t('key')`.
import fr from './fr.json';

export type MessageKey = keyof typeof fr;

/** `{name}`, or `{name|one|many}`: a word that agrees with a number. */
export const PLACEHOLDER = /\{(\w+)(?:\|([^|{}]*)\|([^|{}]*))?\}/g;

/**
 * Replaces each `{name}` in the template with the matching value, and each
 * `{name|one|many}` with the word that goes with it: French counts 0 and 1 as
 * singular.
 */
export function format(template: string, values: Record<string, string | number> = {}): string {
  return template.replace(PLACEHOLDER, (placeholder, name: string, one?: string, many?: string) => {
    const value = values[name];
    if (value === undefined) {
      return placeholder;
    }
    if (one !== undefined && many !== undefined) {
      return Number(value) < 2 ? one : many;
    }
    return String(value);
  });
}

/** The spaces that French never breaks a line on. */
export function unbroken(text: string): string {
  return text.replaceAll('« ', '«\u00a0').replace(/ ([»:;?!%])/g, '\u00a0$1');
}

/** French text for the key, with its values. */
export function t(key: MessageKey, values?: Record<string, string | number>): string {
  return format(unbroken(fr[key]), values);
}

/** Whether a key built at run time exists. */
export function hasMessage(key: string): key is MessageKey {
  return Object.hasOwn(fr, key);
}
