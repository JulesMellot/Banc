// The comments of an export, in the timeline open in Resolve
// (`banc-session review`).

import { openBlock, type Message } from './agent';
import { hasMessage } from './i18n';

export interface CommentedExport {
  id: number;
  title: string;
  number: number;
  file: string;
  timeline: string | null;
  at: number;
  comments: number;
  drawings: number;
  /** Of the project, when the export came out. */
  version: number | null;
}

export interface TimelineCounts {
  comments: number;
  drawings: number;
  comments_there: number;
  drawings_there: number;
  updates: number;
  outside: number;
  other_shape: boolean;
}

export interface TimelineFound {
  state: 'found';
  timeline: string;
  timeline_id: string;
  /** What Banc added before. */
  markers: number;
  pictures: number;
  drawings_on: boolean;
  exports: CommentedExport[];
  chosen: number | null;
  doubts: string[];
  refused: string | null;
  counts: TimelineCounts | null;
}

export interface TimelineAdded {
  state: 'added';
  timeline: string;
  comments: number;
  drawings: number;
  by_address: number;
  left: number;
  outside: number;
}

export type TimelineAnswer =
  | TimelineFound
  | TimelineAdded
  | { state: 'removed'; timeline: string; kept: number; left: number }
  | { state: 'blocked'; reason: string; detail: string[] };

export interface TimelineChoice {
  export: number | null;
  /** A time code, or `timeline` for its start. `null`: that of the file. */
  start: string | null;
}

/** Why nothing was done, in words. */
export function timelineBlock(answer: Extract<TimelineAnswer, { state: 'blocked' }>): Message {
  // Those shared with the versions and the opening have the same words.
  const places = ['timeline', 'originals', 'versions'];
  const key = places.map((place) => `${place}.blocked.${answer.reason}`).find(hasMessage);
  return key === undefined ? openBlock(answer) : { key };
}

/** What a click would add or bring up to date. */
export function toAdd({ counts }: TimelineFound): {
  comments: number;
  drawings: number;
  updates: number;
} {
  if (counts === null) return { comments: 0, drawings: 0, updates: 0 };
  return {
    comments: counts.comments - counts.comments_there,
    drawings: counts.other_shape ? 0 : counts.drawings - counts.drawings_there,
    updates: counts.updates,
  };
}

/** What to know before the click, most important first. */
export function timelineLines(found: TimelineFound): Message[] {
  const { counts, exports, chosen } = found;
  const known = exports.find((one) => one.id === chosen);
  if (counts === null || known === undefined) return [];
  const doubts = found.doubts.flatMap((doubt): Message[] => {
    if (doubt === 'project' && known.version !== null) {
      return [{ key: 'timeline.doubt.project_version', values: { version: known.version } }];
    }
    const key = `timeline.doubt.${doubt}`;
    return hasMessage(key) ? [{ key }] : [];
  });
  const lines: [boolean, Message][] = [
    [
      counts.comments_there + counts.drawings_there > 0,
      {
        key: 'timeline.there',
        values: { comments: counts.comments_there, drawings: counts.drawings_there },
      },
    ],
    [counts.updates > 0, { key: 'timeline.updates', values: { n: counts.updates } }],
    [counts.outside > 0, { key: 'timeline.outside', values: { n: counts.outside } }],
    [counts.other_shape && counts.drawings > 0, { key: 'timeline.other_shape' }],
  ];
  return [...doubts, ...lines.filter(([is]) => is).map(([, line]) => line)];
}

/** How it ended, and what did not go in. */
export function timelineDone(
  answer: Extract<TimelineAnswer, { state: 'added' | 'removed' }>,
): Message[] {
  const { timeline, left } = answer;
  if (answer.state === 'removed') {
    const lines: Message[] = [{ key: 'timeline.removed', values: { timeline } }];
    if (answer.kept > 0) lines.push({ key: 'timeline.kept', values: { n: answer.kept } });
    if (left > 0) lines.push({ key: 'timeline.not_removed', values: { n: left } });
    return lines;
  }
  const { comments, drawings, by_address } = answer;
  const lines: Message[] = [{ key: 'timeline.added', values: { timeline, comments, drawings } }];
  if (by_address > 0) lines.push({ key: 'timeline.by_address', values: { n: by_address } });
  if (left > 0) lines.push({ key: 'timeline.left', values: { n: left } });
  if (drawings > 0) lines.push({ key: 'timeline.before_render' });
  return lines;
}
