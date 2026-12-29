import { locale } from './i18n/current.svelte';
// Display helpers for the admin.
import { ApiError } from './api';
import { CommandError } from './agent';
import { hasMessage, t } from './i18n';

/** "1 h 5 min" from seconds. */
export function duration(seconds: number): string {
  if (seconds < 60) {
    return t('time.duration.seconds', { s: seconds });
  }
  const minutes = Math.round(seconds / 60);
  return minutes < 60
    ? t('time.duration.minutes', { m: minutes })
    : t('time.duration.hours', { h: Math.floor(minutes / 60), m: minutes % 60 });
}

/** Localized text for an error code. */
export function reasonText(code: string): string {
  const key = `error.${code}`;
  return hasMessage(key) ? t(key) : t('error.unknown');
}

/** Localized text for any error caught in the admin. */
export function errorMessage(error: unknown): string {
  if (error instanceof ApiError || error instanceof CommandError) {
    return reasonText(error.code);
  }
  return t('error.unknown');
}

/** Current time in Unix seconds. */
export function nowSeconds(): number {
  return Math.floor(Date.now() / 1000);
}

/** A text of its own, said after something else on the same line. */
export const inSentence = (text: string): string =>
  text.charAt(0).toLocaleLowerCase(locale()) + text.slice(1);

/** "macOS 15.2". On Linux the version already says it: "Debian GNU/Linux 13". */
export function systemText(os: string, version: string | null): string {
  if (!version) {
    return os;
  }
  return version.toLowerCase().includes(os.toLowerCase()) ? version : `${os} ${version}`;
}
