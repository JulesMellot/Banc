import { describe, expect, it } from 'vitest';

import {
  canPlay,
  commandOf,
  faster,
  mayBeSilent,
  placeOf,
  troubleOf,
  type Version,
} from './player';

const version: Version = {
  number: 1,
  added_at: 0,
  size: 1,
  video: 'avc1.640028',
  sound: 'mp4a',
  width: 1920,
  height: 1080,
  rate: [25, 1],
  frames: 100,
  start_frame: null,
  drop_frame: false,
  state: 'ready',
};
const hevc = { ...version, video: 'hvc1.1.6.L120.90' };

const press = (key: string, more = {}) =>
  commandOf({ key, shiftKey: false, ctrlKey: false, metaKey: false, altKey: false, ...more });

describe('the address', () => {
  it('leads to a link or to the page of the team', () => {
    const token = 'A'.repeat(21) + '-_9' + 'z'.repeat(19);
    expect(placeOf(`#${token}`)).toEqual({ kind: 'link', token });
    expect(placeOf('#team-12')).toEqual({ kind: 'team', view: 'team-12' });
  });
  it('refuses anything else', () => {
    for (const hash of ['', '#', '#abc', '#team-', '#../../admin/me/and/further', '#a b'.repeat(9)])
      expect(placeOf(hash)).toBeNull();
  });
});

describe('the keys', () => {
  it('are those of an editing program', () => {
    expect(press(' ')).toEqual({ do: 'toggle' });
    expect(press('ArrowRight')).toEqual({ do: 'step', frames: 1 });
    expect(press('ArrowLeft', { shiftKey: true })).toEqual({ do: 'jump', seconds: -1 });
    expect(press('J')).toEqual({ do: 'jump', seconds: -5 });
    expect(press('k')).toEqual({ do: 'pause' });
    expect(press('l')).toEqual({ do: 'play' });
  });
  it('leave those of the browser alone', () => {
    expect(press('l', { ctrlKey: true })).toBeNull();
    expect(press('ArrowLeft', { altKey: true })).toBeNull();
    expect(press('Tab')).toBeNull();
  });
  it('play faster at each L', () => {
    expect(faster(false, 1)).toBe(1);
    expect(faster(true, 1)).toBe(1.5);
    expect(faster(true, 2)).toBe(2);
  });
});

describe('a video that does not come', () => {
  it('is asked to the browser under its exact name', () => {
    const asked: string[] = [];
    const answer = (type: string) => (asked.push(type), '');
    expect(canPlay(hevc, answer)).toBe(false);
    expect(asked).toEqual(['video/mp4; codecs="hvc1.1.6.L120.90"']);
    expect(canPlay(version, () => 'probably')).toBe(true);
  });
  it('always has a reason in words', () => {
    expect(troubleOf(version, true, false)).toBeNull();
    expect(troubleOf(hevc, false, false)?.title).toBe('review.no_hevc');
    expect(troubleOf(version, false, true)?.title).toBe('review.no_format');
    expect(troubleOf(version, true, true)).toMatchObject({ title: 'review.failed', retry: true });
    // The depot first: nothing plays without it, whatever the browser.
    expect(troubleOf({ ...hevc, state: 'offline' }, false, true)?.title).toBe('review.offline');
    expect(troubleOf({ ...version, state: 'missing' }, true, true)?.title).toBe('review.missing');
  });
  it('may only lack its sound', () => {
    expect(mayBeSilent('sowt')).toBe(true);
    expect(mayBeSilent('mp4a')).toBe(false);
    expect(mayBeSilent(null)).toBe(false);
  });
});

it('opens a comment of the team by its number', () => {
  expect(placeOf('#team-4/12')).toEqual({ kind: 'team', view: 'team-4', comment: 12 });
  expect(placeOf('#team-4')).toEqual({ kind: 'team', view: 'team-4' });
  for (const wrong of ['#team-4/', '#team-4/a', '#team-4/1/2']) {
    expect(placeOf(wrong)?.kind).not.toBe('team');
  }
});
