// Display helpers for the admin. All text comes from fr.json.
import { ApiError } from './api';
import { CommandError } from './agent';
import { hasMessage, t } from './i18n';

/** "il y a 5 min" from Unix seconds. `null`: never. */
export function relativeTime(then: number | null, now: number): string {
  if (then === null) {
    return t('time.never');
  }
  const seconds = Math.max(0, now - then);
  if (seconds < 60) {
    return t('time.just_now');
  }
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) {
    return t('time.minutes', { n: minutes });
  }
  const hours = Math.floor(minutes / 60);
  if (hours < 48) {
    return t('time.hours', { n: hours });
  }
  return t('time.days', { n: Math.floor(hours / 24) });
}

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

/** French text for an error code. */
export function reasonText(code: string): string {
  const key = `error.${code}`;
  return hasMessage(key) ? t(key) : t('error.unknown');
}

/** French text for any error caught in the admin. */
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
