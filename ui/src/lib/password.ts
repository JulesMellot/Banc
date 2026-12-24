import type { MessageKey } from './i18n';

/** The shortest password the server accepts (`banc_server::auth`). */
export const SHORTEST = 12;

/** Why a new password cannot be sent yet, as the key of a text. The server
 * checks again everything but the second typing. */
export function refusal(current: string, next: string, again: string): MessageKey | null {
  // Characters as the server counts them, not UTF-16 units.
  if ([...next].length < SHORTEST) {
    return 'error.weak_password';
  }
  if (next !== again) {
    return 'password.different';
  }
  return next === current ? 'error.same_password' : null;
}
