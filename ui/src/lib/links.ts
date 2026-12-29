// The links of a project in the web admin.
import type { ReviewLink, ReviewMovie } from './api';
import type { MessageKey } from './i18n';
import { mayBeSilent } from './player';

export type LinkState = 'open' | 'ended' | 'cut';

export function stateOf(link: ReviewLink, now: number): LinkState {
  if (link.cut_at !== null) return 'cut';
  return now < link.expires_at ? 'open' : 'ended';
}

/** "05_EXPORTS/Film/Pub_v3.mov" suggests "Pub v3". The team decides: a client
    reads it. */
export function titleOf(path: string): string {
  const name = path.split('/').at(-1) ?? '';
  const bare = name.replace(/\.[^.]+$/, '').replaceAll('_', ' ');
  return bare.replace(/\s+/g, ' ').trim().slice(0, 120);
}

/** What some viewers will not see or hear, said before the link is made. */
export function warningsOf(movie: ReviewMovie): MessageKey[] {
  const warnings: MessageKey[] = [];
  if (/^(hvc1|hev1)/.test(movie.video)) {
    warnings.push('links.warn_hevc');
  } else if (Number.parseInt(movie.video.slice(5, 7), 16) > 100) {
    // Above "High": 10 bits, or 4:2:2.
    warnings.push('links.warn_profile');
  }
  if (mayBeSilent(movie.sound)) {
    warnings.push('links.warn_sound');
  }
  return warnings;
}

/** The links that can take another version. */
export function receiving(links: ReviewLink[], path: string, now: number): ReviewLink[] {
  return links.filter(
    (link) =>
      stateOf(link, now) === 'open' &&
      link.versions.length < 20 &&
      !link.versions.some((version) => version.path === path),
  );
}

/** Another try cannot change what a file is. */
export function worthRetrying(code: string): boolean {
  return !/^(review_(prores|dnxhr|codec|unreadable|variable_rate|not_export)|project_archived)$/.test(
    code,
  );
}
