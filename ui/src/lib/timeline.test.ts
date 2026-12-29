import { describe, expect, it } from 'vitest';

import { t } from './i18n';
import {
  timelineBlock,
  timelineDone,
  timelineLines,
  toAdd,
  type TimelineCounts,
  type TimelineFound,
} from './timeline';

const counts: TimelineCounts = {
  comments: 5,
  drawings: 3,
  comments_there: 2,
  drawings_there: 1,
  updates: 1,
  outside: 0,
  other_shape: false,
};

const found = (more: Partial<TimelineFound> = {}): TimelineFound => ({
  state: 'found',
  timeline: 'Montage',
  timeline_id: 't1',
  markers: 2,
  pictures: 1,
  drawings_on: true,
  exports: [
    {
      id: 3,
      title: 'Film',
      number: 1,
      file: 'film.mp4',
      timeline: 'Montage',
      at: 0,
      comments: 5,
      drawings: 3,
      version: 4,
    },
  ],
  chosen: 3,
  doubts: [],
  refused: null,
  counts,
  ...more,
});

const keys = (lines: { key: string }[]) => lines.map((line) => line.key);

describe('the comments of an export in the timeline', () => {
  it('says why nothing was done', () => {
    const why = (reason: string, ...detail: string[]) =>
      timelineBlock({ state: 'blocked', reason, detail }).key;
    for (const reason of [
      'no_export',
      'other_timeline',
      'other_rate',
      'unknown_rate',
      'start_needed',
      'bad_start',
      'timeline_held',
      'timeline_undone',
      'timeline_changed',
    ]) {
      expect(why(reason)).toBe(`timeline.blocked.${reason}`);
    }
    expect(why('no_timeline')).toBe('originals.blocked.no_timeline');
    expect(why('resolve_needed')).toBe('versions.blocked.resolve_needed');
    expect(why('library_not_selected')).toBe('open.blocked.library_not_selected');
    expect(why('error', 'project_archived')).toBe('error.project_archived');
    expect(why('invented')).toBe('error.unknown');
  });

  it('counts what a click adds', () => {
    expect(toAdd(found())).toEqual({ comments: 3, drawings: 2, updates: 1 });
    const other = found({ counts: { ...counts, other_shape: true } });
    expect(toAdd(other).drawings).toBe(0);
    expect(toAdd(found({ counts: null }))).toEqual({ comments: 0, drawings: 0, updates: 0 });
  });

  it('starts with what may be wrong', () => {
    const lines = timelineLines(
      found({
        doubts: ['name', 'length', 'project', 'invented'],
        counts: { ...counts, outside: 2, other_shape: true },
      }),
    );
    expect(keys(lines)).toEqual([
      'timeline.doubt.name',
      'timeline.doubt.length',
      'timeline.doubt.project_version',
      'timeline.there',
      'timeline.updates',
      'timeline.outside',
      'timeline.other_shape',
    ]);
    expect(timelineLines(found({ counts: null }))).toEqual([]);
    const fresh = { ...counts, comments_there: 0, drawings_there: 0, updates: 0 };
    expect(timelineLines(found({ counts: fresh }))).toEqual([]);
  });

  it('says what did not go in', () => {
    const added = {
      state: 'added',
      timeline: 'Montage',
      comments: 1,
      drawings: 0,
      by_address: 0,
      left: 0,
      outside: 0,
    } as const;
    expect(keys(timelineDone(added))).toEqual(['timeline.added']);
    const more = timelineDone({ ...added, drawings: 2, by_address: 1, left: 1 });
    expect(keys(more)).toEqual([
      'timeline.added',
      'timeline.by_address',
      'timeline.left',
      'timeline.before_render',
    ]);
    const removed = { state: 'removed', timeline: 'Montage', kept: 1, left: 2 } as const;
    expect(keys(timelineDone(removed))).toEqual([
      'timeline.removed',
      'timeline.kept',
      'timeline.not_removed',
    ]);
    for (const { key, values } of [...more, ...timelineDone(removed)]) {
      expect(t(key, values)).not.toContain('{');
    }
  });
});
