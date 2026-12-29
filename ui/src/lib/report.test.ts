import { describe, expect, it } from 'vitest';

import type { Ingest } from './agent';
import type { Clip } from './find';
import { t } from './i18n';
import { asFileName, dayReport, lengthText, reportDays, reportTable } from './report';

const say = ({ key, values }: Parameters<Parameters<typeof reportTable>[1]>[0]) => t(key, values);

const card = (number: number, state: Ingest['state'], more: Partial<Ingest> = {}) =>
  ({
    state,
    started_at: 1000 + number,
    day: 3,
    camera: 'A',
    folder: `01_RUSHES/D03/CAM_A/CARD_0${number}`,
    bytes: 2 * 1024 ** 3,
    clips: 1,
    ...more,
  }) as Ingest;

const clip = (path: string, more: Partial<Clip> = {}): Clip => ({
  path: `01_RUSHES/${path}`,
  size: 1024 ** 3,
  here: true,
  proxy: null,
  proxy_here: false,
  facts: { frames: 1500, rate: { num: 25, den: 1 }, timecode: '10:12:05:00' },
  good: false,
  note: '',
  text: '',
  time: null,
  ...more,
});

const of = (cards: Ingest[], clips: Clip[]) => dayReport(3, cards, clips, 'numbered');

describe('the report of a day', () => {
  it('adds up the cards of this workstation and their clips', () => {
    const report = of(
      [card(2, 'waiting'), card(1, 'safe'), card(1, 'safe', { day: 2 })],
      [
        clip('D03/CAM_A/CARD_01/a.mov', { good: true }),
        clip('D03/CAM_A/CARD_02/b.mov', { note: 'Son à refaire' }),
        clip('D02/CAM_A/CARD_01/c.mov', { good: true }),
      ],
    );
    expect(report).toMatchObject({ clips: 2, seconds: 120, whole: true, atNas: 1, ours: 2 });
    expect(report.at).toBe(1001);
    expect(report.cards.map((one) => one.copies.key)).toEqual([
      'report.copies.both',
      'report.copies.here',
    ]);
    expect(report.noted.map(({ clip }) => clip.path.at(-5))).toEqual(['a', 'b']);
  });

  it('never says that there are two copies when nobody proved it', () => {
    const states = ['copying', 'interrupted', 'stopped', 'changed', 'waiting', 'freed'] as const;
    for (const state of states) {
      const [one] = of([card(1, state)], []).cards;
      expect(one!.copies.key).not.toBe('report.copies.both');
    }
    expect(of([card(1, 'waiting', { held: 4 })], []).cards[0]!.copies.key).toBe(
      'report.copies.held',
    );
    const unknown = card(1, 'later' as Ingest['state']);
    expect(of([unknown], []).cards[0]).toMatchObject({
      atNas: false,
      copies: { key: 'report.copies.check' },
    });
  });

  it('has the cards that another workstation copied, and says nothing of their copies', () => {
    const report = of(
      [card(1, 'safe')],
      [
        clip('D03/CAM_A/CARD_01/a.mov'),
        clip('D03/CAM_B/CARD_01/b.mov'),
        clip('D03/CAM_B/CARD_01/Proxy/c.mov'),
        clip('D03/d.mov'),
      ],
    );
    expect(report.cards.map(({ name, clips, ours }) => [say(name), clips, ours])).toEqual([
      ['Cam A, carte 01', 1, true],
      ['Caméra inconnue', 1, false],
      ['Cam B, carte 01', 2, false],
    ]);
    expect(report).toMatchObject({ atNas: 1, ours: 1 });
    expect(of([], [clip('D03/CAM_B/CARD_01/b.mov')]).at).toBeNull();
  });

  it('says that a length is a part of it', () => {
    const lengths = (clips: number, list: Clip[]) =>
      lengthText(of([card(1, 'safe', { clips })], list).cards[0]!, say, true);
    const known = clip('D03/CAM_A/CARD_01/a.mov');
    const unknown = clip('D03/CAM_A/CARD_01/b.mov', { facts: {} });
    expect(lengths(1, [known])).toBe('1:00');
    expect(lengths(2, [known, unknown])).toBe('au moins 1:00');
    // Not all of them are in the list yet.
    expect(lengths(5, [known])).toBe('au moins 1:00');
    expect(lengths(1, [unknown])).toBe('inconnue');
    expect(lengths(0, [])).toBe('');
  });

  it('gives the days, the latest first', () => {
    const clips = [clip('D01/CAM_A/a.mov'), clip('loose.mov')];
    expect(reportDays([card(1, 'safe')], clips, 'numbered')).toEqual([3, 1]);
    expect(reportDays([], [], 'numbered')).toEqual([]);
  });
});

describe('the table', () => {
  const report = of(
    [card(1, 'safe'), card(2, 'copying')],
    [
      clip('D03/CAM_A/CARD_01/a.mov', { good: true, note: 'Deux; "bonnes"' }),
      clip('D03/CAM_A/CARD_01/b.mov', { note: '=1+1', facts: {} }),
    ],
  );

  it('has a line per clip, and one for a card whose clips are not known yet', () => {
    const lines = reportTable(report, say, ',').split('\r\n');
    expect(lines).toEqual([
      '\ufeffJour;Carte;Plan;Timecode;Durée;Taille (Go);Copies;Bonne prise;Note',
      '3;Cam A, carte 01;a.mov;10:12:05:00;0:01:00;1,00;Ce poste et NAS, vérifiées;Oui;"Deux; ""bonnes"""',
      "3;Cam A, carte 01;b.mov;;;1,00;Ce poste et NAS, vérifiées;;'=1+1",
      '3;Cam A, carte 02;;;;2,00;Copie en cours;;',
      '',
    ]);
  });

  it('has commas where the decimal mark is a point', () => {
    expect(reportTable(report, say, '.')).toContain('3,"Cam A, carte 01",a.mov,');
  });
});

it('gives a name that every system takes', () => {
  expect(asFileName('Mer / montagne : "2", jour 3')).toBe('Mer montagne 2 , jour 3');
});
