import type { PackageState } from '../lib/api';

/** The tone of a state. It is always beside its words. */
export function toneOf(state: PackageState): string {
  switch (state) {
    case 'installed':
      return 'ok';
    case 'failed':
      return 'bad';
    case 'unavailable':
      return 'muted';
    default:
      return 'warn';
  }
}
