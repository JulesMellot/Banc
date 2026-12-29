import { describe, expect, it } from 'vitest';

import {
  CLIPS,
  clockAt,
  LENGTH,
  lineAt,
  momentAt,
  screenOf,
  startOf,
  tracksAt,
  TRAVELS,
  travelled,
} from './day';

const clip = (lane: string, name: string) =>
  CLIPS.find((one) => one.lane === lane && one.name === name)!;

describe('the day of the home page', () => {
  it('goes from moment to moment, and stays inside', () => {
    expect([0, 99, 100, 250, 399, LENGTH].map(momentAt)).toEqual([
      'project',
      'project',
      'card',
      'files',
      'render',
      'render',
    ]);
    expect(startOf('files')).toBe(200);
  });

  it('tells the time', () => {
    expect([0, 50, 100, 200, 300, LENGTH].map(clockAt)).toEqual([
      { h: 9, m: '00' },
      { h: 9, m: '30' },
      { h: 10, m: '00' },
      { h: 11, m: '30' },
      { h: 16, m: '00' },
      { h: 18, m: '00' },
    ]);
  });

  it('never has two clips at once on a machine', () => {
    for (const one of CLIPS) {
      expect(one.to).toBeLessThanOrEqual(LENGTH);
      const over = CLIPS.filter((o) => o !== one && o.lane === one.lane && o.from < one.to);
      expect(over.filter((o) => o.to > one.from)).toEqual([]);
    }
  });

  it('only sends to a machine that then receives', () => {
    for (const { to, at } of TRAVELS) {
      const received = CLIPS.some((one) => one.lane === to && at >= one.from && at < one.to);
      expect(received, `${to} at ${at}`).toBe(true);
    }
    expect(travelled(49, TRAVELS[0]!)).toBe(0);
    expect(travelled(70, TRAVELS[0]!)).toBe(1);
  });

  // The one promise of the drawing that must never be wrong.
  it('says that a card can be formatted only once the NAS has all of it', () => {
    const nas = clip('nas', 'card').to;
    for (let at = 0; at <= LENGTH; at += 1) {
      if (lineAt(at) === 'safe') expect(at).toBeGreaterThanOrEqual(nas);
    }
    expect(lineAt(nas)).toBe('safe');
    expect(lineAt(nas - 1)).toBe('waiting');
    expect(lineAt(clip('lea', 'card').from)).toBe('copying');
  });

  it('announces a render once its file is here', () => {
    expect(lineAt(startOf('render'))).toBe('current');
    expect(lineAt(340)).toBe('rendering');
    expect(lineAt(LENGTH)).toBe('rendered');
  });
});

describe('the window', () => {
  const here = (at: number, name: string) =>
    tracksAt(at, 'paul')
      .find((track) => track.name === name)!
      .blocks.map((block) => block.here);

  it('is that of the person who acts', () => {
    expect(screenOf('card')).toBe('lea');
    expect(screenOf('files')).toBe('paul');
  });

  it('shows what exists elsewhere before it is here', () => {
    expect(here(100, 'original')).toEqual([]);
    expect(here(205, 'original')).toEqual([0, 0, 0, 0]);
    expect(here(205, 'proxy')).toEqual([0, 0, 0, 0]);
    expect(here(236, 'proxy')).toEqual([1, 1, 1, 1]);
  });

  it('only fetches the rushes that were asked for', () => {
    expect(here(LENGTH, 'original')).toEqual([1, 1, 0, 0]);
  });

  it('fills the tracks of Léa as the card is copied', () => {
    const rushes = (at: number) => tracksAt(at, 'lea')[1]!.blocks;
    expect(rushes(100)).toEqual([]);
    expect(rushes(125).length).toBeGreaterThan(0);
    expect(rushes(142).map((block) => block.here)).toEqual([1, 1, 1, 1]);
  });
});
