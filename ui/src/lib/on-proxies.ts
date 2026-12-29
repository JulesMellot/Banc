// The clips made from the proxies of a camera, whose originals come later: how
// many there are, and what a person has to look at. Banc links the originals
// by itself.
import type { ConsolidationGroup, Message, RushesState } from './agent';
import { hasMessage } from './i18n';

export interface OnProxies {
  /** How many are left, for the whole team. */
  line: Message | null;
  /** What keeps an original out, and what may look otherwise. */
  groups: ConsolidationGroup[];
  /** Banc stopped, since a timeline was not as before. */
  stopped: boolean;
  /** Only a person can say to go on. */
  ask: boolean;
}

/** `count` comes from the server, and not from one that is older. */
export function onProxies(count: number | undefined, known: RushesState | null): OnProxies {
  const line: Message | null =
    count !== undefined && count > 0 ? { key: 'rushes.on_proxies', values: { n: count } } : null;
  const links = known?.import?.links;
  if (links === undefined || known?.linking) {
    return { line, groups: [], stopped: false, ask: false };
  }
  const groups: ConsolidationGroup[] = Object.entries(links.kept).map(([why, listing]) => {
    const key = `rushes.kept.${why}`;
    return {
      key: hasMessage(key) ? key : 'rushes.kept',
      n: listing?.count ?? 0,
      names: listing?.names ?? [],
    };
  });
  if (links.graded.count > 0) {
    groups.push({
      key: 'rushes.graded',
      n: links.graded.count,
      names: links.graded.names,
    });
  }
  const ask = links.stopped || (links.kept.doubt?.count ?? 0) > 0;
  return { line, groups, stopped: links.stopped, ask };
}
