import { describe, expect, it } from 'vitest';

import {
  choiceOf,
  handLines,
  isWhole,
  leftLines,
  nameFrom,
  percent,
  progressText,
  stageNote,
  toDecide,
  type ExistingPlan,
  type ExistingReport,
  type Named,
} from './existing';
import { hasMessage } from './i18n';

const plan: ExistingPlan = {
  project: 'Film',
  files: 3,
  count: 3,
  bytes: 10,
  available: 100,
  fits: true,
  places: [],
  cards: [],
  videos: [
    { folder: '/rushes', files: 2, bytes: 5, rushes: true },
    { folder: '/stock', files: 1, bytes: 5, rushes: false },
  ],
  missing: [],
  search_cut: false,
  left: [],
  by_hand: [],
  made: [],
  proxies_left: 0,
  replace: 'on',
  duplicate: null,
};

const report: ExistingReport = {
  files: 3,
  clips: 4,
  waiting: 0,
  replace: 'on',
  missing: [],
  left: [],
  again: [],
  by_hand: [],
  made: [],
  proxies_left: 0,
  version: true,
  duplicate: null,
};

const named = (path: string, reason: string): Named => ({ name: `clip of ${path}`, path, reason });

describe('the name proposed', () => {
  it('is that of the file, from any system', () => {
    expect(nameFrom('/Volumes/A/Montage 3.drp')).toBe('Montage 3');
    expect(nameFrom('D:\\Projets\\Montage 3.DRP')).toBe('Montage 3');
    expect(nameFrom('')).toBe('');
  });
});

describe('what a person agrees to', () => {
  const file = (path: string) => ({ name: path, path, clips: 1 });
  const doubt = { ...file('/b'), lead: 'doubt' as const, files: [{ at: '/x/b', bytes: 1 }] };

  it('takes what is sure, and a doubt only once it is chosen', () => {
    const missing: ExistingPlan['missing'] = [
      { ...file('/a'), lead: 'found', at: '/x/a', bytes: 1 },
      doubt,
      { ...file('/c'), lead: 'other', at: '/x/c' },
      { ...file('/d'), lead: 'none' },
    ];
    expect(choiceOf({ ...plan, missing }, {}, {}).found).toEqual({ '/a': '/x/a' });
    expect(choiceOf({ ...plan, missing }, {}, { '/b': '/x/b', '/c': '/x/c' }).found).toEqual({
      '/a': '/x/a',
      '/b': '/x/b',
    });
    // One that a later search no longer shows.
    expect(choiceOf({ ...plan, missing: [doubt] }, {}, { '/b': '/gone' }).found).toEqual({});
  });

  it('shows first what waits for an answer', () => {
    const missing: ExistingPlan['missing'] = [
      { ...file('/a'), lead: 'found', at: '/x/a', bytes: 1 },
      { ...file('/d'), lead: 'none' },
      doubt,
    ];
    expect(toDecide(missing).map((one) => one.path)).toEqual(['/b', '/d', '/a']);
  });

  it('puts the checked folders in the rushes', () => {
    expect(choiceOf(plan, {}, {}).rushes).toEqual(['/rushes']);
    expect(choiceOf(plan, { '/rushes': false, '/stock': true }, {}).rushes).toEqual(['/stock']);
  });
});

describe('progress', () => {
  it('has words for each step, and a bar when something measures it', () => {
    expect(progressText(null).key).toBe('existing.progress.reading');
    expect(percent(null)).toBeNull();
    const copying = { state: 'copying', done: 5, total: 20, path: 'a' } as const;
    expect(progressText(copying).key).toBe('existing.progress.copying');
    expect(percent(copying)).toBe(25);
    expect(progressText({ state: 'replacing', done: 1, total: 2 }).values).toEqual({
      done: 1,
      total: 2,
    });
    expect(progressText({ state: 'saving' }).key).toBe('existing.progress.saving');
    expect(progressText({ state: 'starting_resolve' }).key).toBe('open.progress.starting_resolve');
    expect(percent({ state: 'saving' })).toBeNull();
    expect(percent({ state: 'comparing', done: 0, total: 0 })).toBeNull();
  });
});

describe('what is left', () => {
  // Those of `banc_session::existing`.
  const reasons = [
    ...['unknown_type', 'not_a_file', 'bad_name', 'other_project', 'part_of_sequence'],
    ...['no_original', 'unreadable', 'busy', 'no_space', 'disk', 'not_published'],
    ...['file_missing', 'refused', 'missing'],
  ];

  it('has a text for every reason', () => {
    for (const reason of reasons) {
      expect(hasMessage(`existing.left.${reason}`), reason).toBe(true);
    }
    expect(hasMessage('existing.by_hand.sequence')).toBe(true);
    expect(hasMessage('existing.by_hand.attached')).toBe(true);
  });

  it('is gathered by reason, and never dropped', () => {
    const files = [named('/a', 'busy'), named('/b', 'disk'), named('/c', 'busy')];
    expect(leftLines(files)).toEqual([
      { key: 'existing.left.busy', names: ['/a', '/c'] },
      { key: 'existing.left.disk', names: ['/b'] },
    ]);
    expect(leftLines([named('/a', 'invented')])[0]?.names).toEqual(['/a']);
  });

  it('names the clips to finish by hand', () => {
    const lines = handLines({ by_hand: [named('/a', 'sequence')], made: ['Composé 1'] });
    expect(lines.map((line) => line.names)).toEqual([['clip of /a'], ['Composé 1']]);
    expect(handLines(plan)).toEqual([]);
  });

  it('is nothing only when all is done', () => {
    expect(isWhole(report)).toBe(true);
    expect(isWhole({ ...report, left: [named('/a', 'bad_name')] })).toBe(true);
    expect(isWhole({ ...report, waiting: 1 })).toBe(false);
    expect(isWhole({ ...report, version: false })).toBe(false);
    expect(isWhole({ ...report, missing: [named('/a', 'missing')] })).toBe(false);
    expect(isWhole({ ...report, again: [named('/a', 'busy')] })).toBe(false);
  });
});

describe('the note of a project', () => {
  it('is only there while something is left', () => {
    const known = (stage: Parameters<typeof stage_>[0]) => stageNote(stage_(stage))?.key ?? null;
    const stage_ = (stage: 'choosing' | 'copying' | 'partial' | 'finished' | null) =>
      ({ state: 'known', stage, file: 'a.drp', report: null }) as const;
    expect(known('choosing')).toBe('existing.note.choosing');
    expect(known('copying')).toBe('existing.note.copying');
    expect(known('partial')).toBe('existing.note.partial');
    expect(known('finished')).toBeNull();
    expect(known(null)).toBeNull();
    expect(stageNote(null)).toBeNull();
    expect(stageNote({ state: 'blocked', reason: 'error', detail: [] })).toBeNull();
  });
});
