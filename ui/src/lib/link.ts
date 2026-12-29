// How a link travels, in words: directly, or through the relay of the server.
import type { Message } from './agent';
import { t, type MessageKey } from './i18n';

/** `banc_proto::direct::Why`, as the side that says it sees it. */
export type Why =
  | 'off'
  | 'blocked_here'
  | 'changing_here'
  | 'blocked_there'
  | 'changing_there'
  | 'searching'
  | 'unknown';

/** `banc_proto::direct::Way`. */
export interface Way {
  relayed: boolean;
  since_secs: number;
  latency_ms: number | null;
  /** Only for a relayed link. */
  why?: Why | null;
}

/** `banc_proto::local::PeerWay`. */
export interface PeerWay extends Way {
  key: string;
  name: string | null;
  purpose: 'collaboration' | 'files' | 'unknown';
}

function lasting(seconds: number): Message {
  if (seconds < 60) {
    return { key: 'link.moment' };
  }
  if (seconds < 3600) {
    return { key: 'link.minutes', values: { n: Math.floor(seconds / 60) } };
  }
  if (seconds < 86_400) {
    return { key: 'link.hours', values: { n: Math.floor(seconds / 3600) } };
  }
  return { key: 'link.days', values: { n: Math.floor(seconds / 86_400) } };
}

/** "Directe depuis 3 h, 14 ms". */
export function wayText(way: Way): string {
  const { key, values } = lasting(way.since_secs);
  const text = t(way.relayed ? 'link.relayed' : 'link.direct', { since: t(key, values) });
  return way.latency_ms === null ? text : t('link.with_latency', { text, ms: way.latency_ms });
}

/**
 * Why a link is relayed, if it is. A reason names the machine or the server:
 * the window sees the first as "here", the web admin the second.
 */
export function whyKey(way: Way, from: 'machine' | 'server'): MessageKey | null {
  if (!way.relayed) {
    return null;
  }
  const other = from === 'machine' ? 'server' : 'machine';
  switch (way.why) {
    case 'off':
      return 'link.why.off';
    case 'searching':
      return 'link.why.searching';
    case 'blocked_here':
      return `link.why.blocked_${from}`;
    case 'blocked_there':
      return `link.why.blocked_${other}`;
    case 'changing_here':
      return `link.why.changing_${from}`;
    case 'changing_there':
      return `link.why.changing_${other}`;
    default:
      return 'link.why.unknown';
  }
}
