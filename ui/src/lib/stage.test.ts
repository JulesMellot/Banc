import { describe, expect, it } from 'vitest';

import {
  blocks,
  card,
  COPY_S,
  COUNT,
  filledAt,
  isOver,
  joinSteps,
  largeLogo,
  lines,
  opening,
  SEND_S,
  showsWelcome,
  slot,
  smallLogo,
  team,
  teamSpan,
  trial,
  trialTracks,
  type Box,
} from './stage';

const SIZES = [
  { w: 1000, h: 680 },
  { w: 640, h: 460 },
  { w: 2560, h: 1300 },
];
const meets = (a: Box, b: Box) =>
  a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;

describe.each(SIZES)('the clips in $w × $h', (size) => {
  it('are the same ones in every scene', () => {
    const rows = [{ x: 200, y: 100, w: 400, h: 40 }];
    expect(opening(size)).toHaveLength(COUNT);
    expect(smallLogo(size).clips).toHaveLength(COUNT);
    expect(largeLogo(size).clips).toHaveLength(COUNT);
    // The first one is this workstation, then the card.
    expect(team(size)).toHaveLength(COUNT - 1);
    expect(blocks(size, false)).toHaveLength(COUNT - 1);
    expect(lines(rows, size)).toHaveLength(COUNT - 1);
    expect(lines([], size)).toHaveLength(COUNT - 1);
  });

  it('fill the window at the opening, without a hole', () => {
    for (let track = 0; track < 7; track++) {
      const clips = opening(size).slice(track * 7, track * 7 + 7);
      expect(clips[0]!.x).toBeLessThanOrEqual(0);
      expect(clips[6]!.x + clips[6]!.w).toBeGreaterThanOrEqual(size.w);
      clips.slice(1).forEach((clip, i) => {
        expect(clip.w).toBeGreaterThan(0);
        expect(clip.x - clips[i]!.x - clips[i]!.w).toBeCloseTo(5);
      });
    }
  });

  it('leave its place to this workstation, and run without meeting', () => {
    const clips = team(size).map((clip) => clip.lit);
    clips.forEach((clip, i) => {
      expect(meets(clip, slot(size))).toBe(false);
      expect(clip.x + clip.w).toBeLessThanOrEqual(size.w / 2 + teamSpan(size));
      expect(clips.slice(i + 1).some((other) => meets(clip, other))).toBe(false);
    });
  });

  it('show the card and both copies inside the window', () => {
    const [here, nas] = trialTracks(size);
    const start = card(size);
    expect(meets(start, here)).toBe(false);
    expect(meets(here, nas)).toBe(false);
    expect(nas.y + nas.h).toBeLessThan(size.h);
    expect(isOver(size, start)).toBe(false);
    expect(isOver(size, { ...start, y: here.y })).toBe(true);
    expect(isOver(size, { ...start, x: 0, y: here.y })).toBe(false);
  });
});

describe('the trial card', () => {
  it('is safe only once both copies are there', () => {
    expect(trial(0)).toEqual({ state: 'copying', percent: 0 });
    expect(trial(COPY_S - 0.01)).toEqual({ state: 'copying', percent: 99 });
    expect(trial(COPY_S)).toEqual({ state: 'sending' });
    expect(trial(COPY_S + SEND_S)).toEqual({ state: 'safe' });
    for (const block of blocks(SIZES[0]!, true)) {
      // Each block takes 0.28 s to fill.
      const full = filledAt(block) + 0.28;
      expect(full).toBeLessThanOrEqual(block.nas ? COPY_S + SEND_S : COPY_S);
    }
  });
});

describe('the steps of joining', () => {
  const told = (...args: Parameters<typeof joinSteps>) =>
    joinSteps(...args).map(({ step, state }) => `${step} ${state}`);

  it('follow what happens', () => {
    expect(told(true, ['installing'], false)).toEqual([
      'installing now',
      'starting later',
      'joining later',
    ]);
    expect(told(true, ['installing', 'starting', 'joining'], false)).toEqual([
      'installing done',
      'starting done',
      'joining now',
    ]);
    expect(told(true, ['installing', 'starting', 'joining'], true)).toEqual([
      'installing done',
      'starting done',
      'joining done',
    ]);
  });

  it('do not name what was not needed', () => {
    expect(told(false, ['joining'], false)).toEqual(['joining now']);
    expect(told(false, ['starting', 'installing'], false)).toEqual([
      'installing now',
      'starting later',
      'joining later',
    ]);
  });
});

describe('the first launch', () => {
  const first = { join: true, revoked: false, seen: false, arriving: false };
  it.each([
    ['a new workstation', first, true],
    ['one that has just joined', { ...first, join: false, seen: true, arriving: true }, true],
    ['one that was in a team', { ...first, seen: true }, false],
    ['one taken out of its team', { ...first, revoked: true }, false],
    ['one in a team', { ...first, join: false }, false],
  ])('%s', (_, now, shown) => {
    expect(showsWelcome(now)).toBe(shown);
  });
});
