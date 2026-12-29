import { describe, expect, it } from 'vitest';

import type { Ingest } from './agent';
import type { Clip } from './find';
import { around, gridHeight, shotDays, shotLine, shotName, wantedClips } from './shots';

const clip = (path: string, more: Partial<Clip> = {}): Clip => ({
  path: `01_RUSHES/${path}`,
  size: 1,
  here: true,
  proxy: null,
  proxy_here: false,
  facts: {},
  good: false,
  note: '',
  text: path.toLowerCase(),
  time: null,
  ...more,
});

const clips = [
  clip('D02/CAM_A/CARD_01/a10.mov', { good: true }),
  clip('D02/CAM_A/CARD_01/a2.mov'),
  clip('D10/CAM_B/CARD_01/b.mov'),
  clip('D10/CAM_A/CARD_10/c.mov'),
  clip('D10/CAM_A/CARD_02/d.mov', { good: true }),
  clip('D10/loose.mov'),
  clip('old/e.mov'),
];
const all = { typed: '', good: false, card: null };
const names = (list: Clip[]) => list.map(({ path }) => shotName(path));

describe('the clips of a shoot', () => {
  const copied = [
    { day: 10, started_at: 50 },
    { day: 10, started_at: 40 },
  ] as Ingest[];
  const days = shotDays(clips, 'numbered', copied);

  it('come by day, the latest first, and those without a day last', () => {
    expect(days.map(({ day, count, at }) => [day, count, at])).toEqual([
      [10, 4, 40],
      [2, 2, null],
      [null, 1, null],
    ]);
  });

  it('come by camera and card in a day, in the order of their numbers', () => {
    expect(days[0]!.cards.map(({ name, clips }) => [name?.values, names(clips)])).toEqual([
      [{ camera: 'A', card: '02' }, ['d']],
      [{ camera: 'A', card: '10' }, ['c']],
      [{ camera: 'B', card: '01' }, ['b']],
      [undefined, ['loose']],
    ]);
    expect(names(days[1]!.cards[0]!.clips)).toEqual(['a2', 'a10']);
  });

  it('are looked at one after the other, across the cards and the days', () => {
    const from = around(days, '01_RUSHES/D10/loose.mov');
    expect(names([from.before!, from.clip!, from.after!])).toEqual(['b', 'loose', 'a2']);
    expect(around(days, '01_RUSHES/D10/CAM_A/CARD_02/d.mov').before).toBeNull();
    expect(around(days, 'gone.mov')).toEqual({ before: null, clip: null, after: null });
  });

  it('can be only the good takes, those of a card, or those that have the words', () => {
    expect(names(wantedClips(clips, all))).toHaveLength(7);
    expect(names(wantedClips(clips, { ...all, good: true }))).toEqual(['a10', 'd']);
    const card = '01_RUSHES/D10/CAM_A/CARD_1';
    expect(wantedClips(clips, { ...all, card })).toEqual([]);
    expect(names(wantedClips(clips, { ...all, card: `${card}0` }))).toEqual(['c']);
    expect(names(wantedClips(clips, { ...all, typed: 'cam_a', good: true }))).toHaveLength(2);
  });
});

describe('a tile', () => {
  it('has the note, or what is known of the clip', () => {
    const facts = { timecode: '10:12:05:00', focal_length: 35, f_stop: 2.8, iso: 800 };
    expect(shotLine(clip('a.mov', { facts }), ',')).toBe('10:12, 35 mm, f/2,8');
    expect(shotLine(clip('a.mov', { facts: { iso: 800 } }), ',')).toBe('800 ISO');
    expect(shotLine(clip('a.mov', { facts, note: 'La bonne' }), ',')).toBe('La bonne');
    expect(shotLine(clip('a.mov'), ',')).toBe('');
  });

  it('takes the room that was kept for it', () => {
    // Four of 180 px across, 101.25 px high.
    expect(gridHeight(4, 756)).toBe(Math.round(101.25 + 46));
    expect(gridHeight(5, 756)).toBe(Math.round(2 * (101.25 + 46) + 16));
    expect(gridHeight(1, 100)).toBeGreaterThan(0);
  });
});
