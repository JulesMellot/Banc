import { describe, expect, it } from 'vitest';

import type { Ingest, Plugged } from './agent';
import type { Project } from './api';
import { messages, t } from './i18n';
import {
  cardAbout,
  cardLanes,
  copiedIn,
  dayBefore,
  dayTracks,
  filesToFree,
  filled,
  howLong,
  inHand,
  isSlow,
  newlySafe,
  offersFreeing,
  QUEUED,
  READING,
  room,
  secondsFor,
  sentIn,
  shootDay,
  shootProject,
  toCopy,
  toSend,
} from './shoot';

const TZ = 'Europe/Paris';
/** 29 December 2026, 15:00 in Paris. */
const NOW = Date.UTC(2026, 11, 29, 14) / 1000;
const HOUR = 3600;
const GB = 1024 ** 3;

const card = (camera: string, number: number, more: Partial<Ingest> = {}): Ingest => ({
  state: 'safe',
  started_at: NOW - HOUR,
  source: `/media/${camera}${number}`,
  day: 3,
  camera,
  folder: `01_RUSHES/D0${more.day ?? 3}/Cam${camera}/Carte0${number}`,
  files: 10,
  bytes: 100 * GB,
  clips: 8,
  copied: 10,
  copied_bytes: 100 * GB,
  published: 10,
  at_depot: 10,
  at_depot_bytes: 100 * GB,
  confirmed_at: null,
  stopped: null,
  changed: [],
  changed_total: 0,
  left_out: [],
  left_out_total: 0,
  ...more,
});
const text = ({ key, values }: { key: Parameters<typeof t>[0]; values?: object }) =>
  t(key, values as never).replaceAll('\u00a0', ' ');
const names = (cards: Ingest[]) => cards.map((one) => one.camera + cardOf(one));
const cardOf = (one: Ingest) => one.folder.slice(-1);

describe('the project of the day', () => {
  const project = (id: number, created_at: number) => ({ id, created_at }) as Project;

  it('is the last one used, unless a newer one was created since', () => {
    const all = [project(1, 100), project(2, 200)];
    expect(shootProject(all, { project: 1, at: 300 })?.id).toBe(1);
    expect(shootProject(all, { project: 1, at: 150 })?.id).toBe(2);
    expect(shootProject(all, null)?.id).toBe(2);
    // Archived since.
    expect(shootProject(all, { project: 9, at: 300 })?.id).toBe(2);
    expect(shootProject([], { project: 1, at: 300 })).toBeNull();
  });
});

describe('the day', () => {
  const yesterday = NOW - 24 * HOUR;

  it('is the one of the cards copied today, then the next one', () => {
    const before = card('A', 1, { day: 2, started_at: yesterday });
    expect(shootDay([], NOW, TZ)).toEqual({ day: 1, cards: [] });
    expect(shootDay([before], NOW, TZ)).toEqual({ day: 3, cards: [] });
    const [late, early] = [card('B', 1), card('A', 1, { started_at: NOW - 5 * HOUR })];
    const today = shootDay([late, before, early], NOW, TZ);
    expect([today.day, names(today.cards)]).toEqual([3, ['A1', 'B1']]);
  });

  it('goes on after midnight', () => {
    const midnight = Date.UTC(2026, 11, 29, 23, 30) / 1000;
    const evening = card('A', 1, { started_at: midnight - 2 * HOUR });
    expect(shootDay([evening], midnight, TZ).cards).toHaveLength(1);
    expect(shootDay([evening], midnight + 9 * HOUR, TZ).cards).toHaveLength(0);
  });

  it('tells the day before, without a word too many', () => {
    const old = { day: 2, started_at: yesterday };
    expect(dayBefore([], 3)).toBeNull();
    expect(text(dayBefore([card('A', 1, old), card('B', 1, old)], 3)!)).toBe(
      'Jour 2 : 2 cartes, tout est au NAS.',
    );
    expect(text(dayBefore([card('A', 1, { ...old, state: 'waiting' })], 3)!)).toBe(
      "Jour 2 : 1 carte, le NAS n'a pas encore tout.",
    );
  });
});

describe('the cards in hand', () => {
  const cards = [
    card('A', 1, { started_at: 1 }),
    card('B', 1, { started_at: 2, state: 'waiting' }),
    card('A', 2, { started_at: 3 }),
    card('B', 2, { started_at: 4 }),
  ];

  it('are the last one of each camera and any not safe, newest first', () => {
    expect(names(inHand(cards, { day: 3, cards }))).toEqual(['B2', 'A2', 'B1']);
  });

  it('never leave out a card of another day that is not safe', () => {
    const lost = card('C', 1, { day: 2, state: 'interrupted', started_at: 0 });
    const freed = card('D', 1, { day: 2, state: 'freed', started_at: 0 });
    expect(names(inHand([...cards, lost, freed], { day: 3, cards }))).toContain('C1');
    expect(names(inHand([lost, freed], { day: 4, cards: [] }))).toEqual(['C1']);
  });
});

describe('what is said of a card', () => {
  const said = (one: Ingest, online = true) => cardAbout(one, online).map(text).join(' ');

  it('tells when it can be unplugged', () => {
    expect(said(card('A', 1, { state: 'copying' }))).toBe('100 Go. Laissez-la branchée.');
    expect(said(card('A', 1, { state: 'waiting' }))).toBe(
      '8 plans, 100 Go. Copie vérifiée ici, vous pouvez la débrancher.',
    );
    expect(said(card('A', 1, { state: 'waiting' }), false)).toMatch(/Gardez-la de côté\.$/);
    expect(said(card('A', 1))).toMatch(/Deux copies vérifiées/);
    // An older agent does not count the clips.
    expect(said(card('A', 1, { state: 'waiting', clips: undefined }))).toMatch(/^100 Go\./);
  });

  it('never lets one format a card before its copy', () => {
    for (const { key } of [QUEUED.text, READING.text]) {
      expect(messages('fr')[key]).toMatch(/^Ne formatez pas/);
      expect(messages('en')[key]).toMatch(/^Do not format it/);
    }
  });

  it('draws what each side has, and all of it only at the end', () => {
    const copying = card('A', 1, { state: 'copying', copied: 4, at_depot_bytes: 90 * GB });
    // The NAS cannot have more than what is here.
    expect(cardLanes(copying, null)).toEqual([
      { side: 'here', part: 0.4 },
      { side: 'nas', part: 0.4 },
    ]);
    const waiting = card('A', 1, { state: 'waiting', at_depot: 5, at_depot_bytes: undefined });
    expect(cardLanes(waiting, null)[1]?.part).toBe(0.5);
    expect(cardLanes(card('A', 1), null)).toEqual([]);
    expect([filled(0, 36), filled(0.999, 36), filled(1, 36)]).toEqual([0, 35, 36]);
  });
});

describe('how long', () => {
  it('counts what still leaves, without the rushes held back', () => {
    const half = { state: 'waiting' as const, at_depot_bytes: 40 * GB };
    expect(toSend(card('A', 1))).toBe(0);
    expect(toSend(card('A', 1, half))).toBe(60 * GB);
    expect(toSend(card('A', 1, { ...half, held_bytes: 60 * GB }))).toBe(0);
    const first = card('A', 1, { ...half, started_at: 1 });
    const second = card('B', 1, { ...half, started_at: 2 });
    expect(sentIn(first, [second, first], GB)).toBe(60);
    expect(sentIn(second, [second, first], GB)).toBe(120);
    expect(isSlow([first, second], GB)).toBe(false);
    expect(isSlow([first, second], GB / 100)).toBe(true);
  });

  it('says nothing without a speed', () => {
    for (const rate of [0, null, undefined]) {
      expect(secondsFor(10, rate)).toBeNull();
      expect(isSlow([card('A', 1, { state: 'waiting', at_depot_bytes: 0 })], rate)).toBe(false);
    }
  });

  it('follows the pace of the copy', () => {
    const from = { at: 0, percent: 10 };
    expect(copiedIn(null, from)).toBeNull();
    expect(copiedIn(from, { at: 1000, percent: 30 })).toBeNull();
    expect(copiedIn(from, { at: 60_000, percent: 11 })).toBeNull();
    expect(copiedIn(from, { at: 60_000, percent: 40 })).toBeCloseTo(120);
  });

  it('is said in minutes and hours', () => {
    const say = (seconds: number) => text(howLong(seconds));
    expect([5, 720, 3900, 50_000].map(say)).toEqual(['1 min', '12 min', '1 h 05', '14 h']);
  });
});

describe('the space', () => {
  const space = (available: number) => ({ available, total: 4000 * GB, opened: {} });

  it('is counted in cards of the day', () => {
    expect(room(space(550 * GB), [card('A', 1), card('B', 1)])).toBe(5);
    expect(room(space(550 * GB), [])).toBeNull();
    expect(room(null, [card('A', 1)])).toBeNull();
  });

  it('is only offered when it helps, and when something can go', () => {
    expect(offersFreeing(1, [card('A', 1)])).toBe(true);
    expect(offersFreeing(2, [card('A', 1)])).toBe(false);
    expect(offersFreeing(null, [card('A', 1)])).toBe(false);
    for (const state of ['waiting', 'changed', 'freed', 'copying'] as const) {
      expect(offersFreeing(0, [card('A', 1, { state })])).toBe(false);
    }
  });

  it('only frees the files of cards that are safe', () => {
    const file = (path: string) => ({ path, size: 1 });
    const cards = [card('A', 1), card('A', 2, { state: 'waiting' }), card('B', 1, { loose: true })];
    const files = [
      file('01_RUSHES/D03/CamA/Carte01/a.mxf'),
      file('01_RUSHES/D03/CamA/Carte01b/a.mxf'),
      file('01_RUSHES/D03/CamA/Carte02/a.mxf'),
      file('01_RUSHES/D03/CamB/Carte01/a.mxf'),
      file('03_AUDIO/a.wav'),
    ];
    expect(filesToFree(files, cards)).toEqual([files[0]]);
  });
});

describe('the tracks', () => {
  it('have one line per camera, filled once at the NAS', () => {
    const cards = [
      card('B', 1, { bytes: 100 }),
      card('A', 1, { bytes: 150 }),
      card('A', 2, { bytes: 50, state: 'waiting' }),
      card('B', 2, { bytes: 50, state: 'freed' }),
    ];
    const drawn = dayTracks(cards).map(({ camera, blocks }) => [
      camera,
      ...blocks.map(({ width, atNas }) => `${width} ${atNas}`),
    ]);
    expect(drawn).toEqual([
      ['A', '0.75 true', '0.25 false'],
      ['B', '0.5 true', '0.25 true'],
    ]);
  });
});

describe('the one button', () => {
  const plugged = (source: string, copied = false): Plugged => ({ source, name: source, copied });

  it('copies all that is new, says what is known, or asks', () => {
    const [a, b, c] = [plugged('a'), plugged('b', true), plugged('c')];
    expect(toCopy([a, b, c], [])).toEqual({ what: 'copy', cards: [a, c] });
    expect(toCopy([a, b, c], ['a'])).toEqual({ what: 'copy', cards: [c] });
    expect(toCopy([b], [])).toEqual({ what: 'known', cards: [b] });
    expect(toCopy([], [])).toEqual({ what: 'choose' });
  });
});

describe('the sound', () => {
  it('is for a card that this window saw become safe', () => {
    const waiting = card('A', 1, { state: 'waiting' });
    expect(newlySafe([waiting], [card('A', 1)])).toHaveLength(1);
    // Already so when the window opened, or at the last look.
    expect(newlySafe([], [card('A', 1)])).toHaveLength(0);
    expect(newlySafe([card('A', 1)], [card('A', 1)])).toHaveLength(0);
    expect(newlySafe([waiting], [card('A', 1, { loose: true })])).toHaveLength(0);
    expect(newlySafe([waiting], [card('A', 1, { state: 'freed' })])).toHaveLength(0);
  });
});
