// The page of a link: what a key does, what the browser can play, and what to
// say when the video does not come. Components only show the answer.
import type { Clock } from './frames';
import type { MessageKey } from './i18n';

export interface Version extends Clock {
  number: number;
  added_at: number;
  size: number;
  /** As browsers name them: "avc1.640028", "hvc1.1.6.L120.90". */
  video: string;
  /** Four letters of the file. */
  sound: string | null;
  width: number;
  height: number;
  /** `ended`: only the team still reads what was said. */
  state: 'ready' | 'offline' | 'missing' | 'ended';
}

export interface Shown {
  title: string;
  expires_at: number;
  team: boolean;
  versions: Version[];
  /** Who tells the browser its address, for a video straight from where it is
      kept. Empty: through the server. Not from an older server. */
  direct?: string[];
}

/** What the browser takes as it plays, in bytes per second. */
export function rateOf({ size, frames, rate }: Version): number {
  return (size * rate[0]) / (rate[1] * Math.max(frames, 1));
}

/** Where the address leads. The token stays after the `#`: a browser never
    sends that part. */
export function placeOf(
  hash: string,
): { kind: 'team'; view: string; comment?: number } | { kind: 'link'; token: string } | null {
  const text = hash.replace(/^#/, '');
  // "team-4/12": the comment 12 of the link 4, from a note in Resolve.
  const team = /^(team-\d{1,15})(?:\/(\d{1,15}))?$/.exec(text);
  if (team?.[1]) {
    const comment = team[2] === undefined ? {} : { comment: Number(team[2]) };
    return { kind: 'team', view: team[1], ...comment };
  }
  return /^[\w-]{20,100}$/.test(text) ? { kind: 'link', token: text } : null;
}

export const SPEEDS = [0.25, 0.5, 1, 1.5, 2] as const;

export type Command =
  | { do: 'toggle' }
  | { do: 'pause' }
  | { do: 'play' }
  | { do: 'step'; frames: number }
  | { do: 'jump'; seconds: number }
  | { do: 'start' }
  | { do: 'end' }
  | { do: 'mute' }
  | { do: 'full' }
  | { do: 'comment' };

interface Key {
  key: string;
  shiftKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
}

/** As in an editing program. `null`: the key is not for the player. */
export function commandOf(event: Key): Command | null {
  if (event.ctrlKey || event.metaKey || event.altKey) return null;
  const side = event.shiftKey ? 'jump' : 'step';
  switch (event.key) {
    case ' ':
      return { do: 'toggle' };
    case 'ArrowLeft':
      return side === 'jump' ? { do: 'jump', seconds: -1 } : { do: 'step', frames: -1 };
    case 'ArrowRight':
      return side === 'jump' ? { do: 'jump', seconds: 1 } : { do: 'step', frames: 1 };
    case 'Home':
      return { do: 'start' };
    case 'End':
      return { do: 'end' };
  }
  switch (event.key.toLowerCase()) {
    // Browsers do not play backwards.
    case 'j':
      return { do: 'jump', seconds: -5 };
    case 'k':
      return { do: 'pause' };
    case 'l':
      return { do: 'play' };
    case 'm':
      return { do: 'mute' };
    case 'f':
      return { do: 'full' };
    case 'c':
      return { do: 'comment' };
    default:
      return null;
  }
}

/** The speed after one more L: faster each time, as in Resolve. */
export function faster(playing: boolean, speed: number): number {
  if (!playing) return speed;
  return SPEEDS.find((one) => one > speed) ?? speed;
}

const isHevc = (video: string) => /^(hvc1|hev1)/.test(video);

/** Asked with the exact name of the file: "HEVC" alone says nothing. */
export function canPlay(version: Version, ask: (type: string) => string): boolean {
  return ask(`video/mp4; codecs="${version.video}"`) !== '';
}

/** What the page says instead of a black picture. */
export function troubleOf(
  version: Version,
  playable: boolean,
  failed: boolean,
): { title: MessageKey; text: MessageKey; retry: boolean } | null {
  if (version.state === 'offline') {
    return { title: 'review.offline', text: 'review.offline_text', retry: false };
  }
  if (version.state === 'ended') {
    return { title: 'review.ended', text: 'review.ended_text', retry: false };
  }
  if (version.state === 'missing') {
    return { title: 'review.missing', text: 'review.missing_text', retry: false };
  }
  if (!playable) {
    return isHevc(version.video)
      ? { title: 'review.no_hevc', text: 'review.no_hevc_text', retry: false }
      : { title: 'review.no_format', text: 'review.no_format_text', retry: false };
  }
  return failed ? { title: 'review.failed', text: 'review.failed_text', retry: true } : null;
}

/** Sound that few browsers decode: the video plays without it. */
export function mayBeSilent(sound: string | null): boolean {
  return sound !== null && !['mp4a', '.mp3', 'Opus', 'fLaC'].includes(sound);
}
