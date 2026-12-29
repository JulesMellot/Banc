// The first launch, drawn with clips that never leave the screen: they fill a
// timeline, fold into the B of Banc, become the timeline of the team, then the
// window. Where they stand in each scene follows from the size of the window,
// and is decided here. `app/painter.ts` moves and draws them.
import type { JoinStep } from './join';

export interface Size {
  w: number;
  h: number;
}
export interface Box extends Size {
  x: number;
  y: number;
}
/** Tokens of styles.css: no color is written here. */
export const INKS = [
  'fg',
  'raised',
  'line',
  'edge',
  'accent',
  'on-accent',
  'clip-a',
  'clip-b',
  'ok',
] as const;
export type Ink = (typeof INKS)[number];

export interface Shape extends Box {
  ink: Ink;
  /** Radius of the corners on each side. */
  left: number;
  right: number;
  /** The cut corner of a memory card. */
  cut: number;
  /** How much of it is filled, outlined, and named, from 0 to 1. */
  fill: number;
  outline: number;
  text: number;
}

/** The clips. The first one is the hero: this workstation, then the card. */
export const COUNT = 49;

export function shape(box: Box, ink: Ink, rest: Partial<Shape> = {}): Shape {
  return { ...box, ink, left: 5, right: 5, cut: 0, fill: 1, outline: 0, text: 0, ...rest };
}

/** The same drawing at each launch. */
function dice(seed: number): () => number {
  let state = seed;
  return () => (state = (state * 16807) % 2147483647) / 2147483647;
}

/** Cuts a length in parts, each with its place. */
function cuts(length: number, weights: number[]): { at: number; long: number }[] {
  const sum = weights.reduce((a, b) => a + b, 0);
  let at = 0;
  return weights.map((weight) => {
    const part = { at, long: (weight / sum) * length };
    at += part.long;
    return part;
  });
}

const OPENING_TRACKS = 7;
const OPENING_INKS: Ink[] = [
  'raised',
  'accent',
  'line',
  'clip-a',
  'raised',
  'fg',
  'clip-b',
  'line',
];
const trackOf = (clip: number) => Math.floor(clip / OPENING_TRACKS);
/** Whether a clip ends in the upper half of the B. */
export const isUpper = (clip: number) => trackOf(clip) < 3;

/** A timeline that fills the window, edge to edge. */
export function opening(size: Size): Shape[] {
  const roll = dice(11);
  const tall = size.h / OPENING_TRACKS;
  return Array.from({ length: OPENING_TRACKS }, (_, track) =>
    cuts(
      size.w + 16,
      Array.from({ length: OPENING_TRACKS }, () => 0.35 + 2 * roll() ** 1.6),
    ).map(({ at, long }, i) =>
      shape(
        { x: at - 5.5, y: track * tall + 2.5, w: long - 5, h: tall - 5 },
        OPENING_INKS[(track * 3 + i * 2 + (i > 3 ? 1 : 0)) % OPENING_INKS.length]!,
        { left: 7, right: 7 },
      ),
    ),
  ).flat();
}

/** The B of the icon (`src-tauri/icons/make.py`), on its grid. */
export function logo(x: number, y: number, unit: number): { head: Shape; clips: Shape[] } {
  const half = (top: number, long: number, tall: number) =>
    shape({ x: x + 6 * unit, y: y + top * unit, w: long * unit, h: tall * unit }, 'accent', {
      left: 0,
      right: (tall * unit) / 2,
    });
  return {
    head: shape({ x, y, w: 4 * unit, h: 22 * unit }, 'fg', {
      left: 0.8 * unit,
      right: 0.8 * unit,
    }),
    clips: Array.from({ length: COUNT }, (_, i) =>
      isUpper(i) ? half(0, 11, 9) : half(11, 14, 11),
    ),
  };
}

export function smallLogo({ w, h }: Size) {
  const unit = h / 62;
  return logo(w / 2 - 10 * unit, h / 2 - 11 * unit, unit);
}
export function largeLogo({ w, h }: Size) {
  const unit = h / 25;
  return logo(w / 2, h / 2 - 11 * unit, unit);
}

const TEAM_TRACKS = 6;
/** The track of this workstation in the timeline of the team. */
const MINE = 3;
const TEAM_INKS: Ink[] = ['clip-a', 'clip-b', 'fg', 'clip-a', 'clip-b'];

function teamTrack({ w, h }: Size, track: number): Box {
  const gap = h * 0.02;
  const tall = (h - gap * TEAM_TRACKS) / TEAM_TRACKS;
  return { x: w / 2, y: gap / 2 + track * (tall + gap), w: w / 2, h: tall };
}

/** Where this workstation takes its place. */
export function slot(size: Size): Box {
  const track = teamTrack(size, MINE);
  return { ...track, x: track.x + size.w * 0.022, w: size.w * 0.404 };
}

export interface TeamClip {
  /** The step of joining that gives its color to this clip. */
  step: number;
  waiting: Shape;
  lit: Shape;
}
/** After how much a clip that left on the left comes back on the right. */
export const teamSpan = (size: Size) => size.w * 1.1;

/** The other clips, from the second one. */
export function team(size: Size): TeamClip[] {
  const roll = dice(7);
  const tracks = Array.from({ length: TEAM_TRACKS }, (_, i) => i).filter((i) => i !== MINE);
  return tracks.flatMap((track, order) =>
    cuts(
      teamSpan(size),
      Array.from({ length: order < 3 ? 10 : 9 }, () => 0.4 + 1.7 * roll()),
    ).map(({ at, long }, i) => {
      const place = teamTrack(size, track);
      const box = { ...place, x: place.x + at, w: Math.max(2, long - 7) };
      return {
        step: order % 3,
        waiting: shape(box, i % 3 === 0 ? 'line' : 'raised'),
        lit: shape(box, TEAM_INKS[(order + i * 2) % TEAM_INKS.length]!),
      };
    }),
  );
}

export const playhead = ({ w, h }: Size, seen = 1) =>
  shape({ x: w / 2 - 2, y: 0, w: seen ? 3 : 0, h }, 'fg', { left: 0, right: 0, fill: seen });

/** This workstation is in the team: its clip fills the window. */
export const flood = ({ w, h }: Size) =>
  shape({ x: -20, y: -20, w: w + 40, h: h + 40 }, 'accent', { left: 0, right: 0 });

const BLOCKS = (COUNT - 1) / 2;
/** The card to try with, before it is copied. */
export function card({ w, h }: Size, ink: Ink = 'fg'): Shape {
  const tall = h * 0.33;
  return shape({ x: w * 0.516, y: h * 0.1, w: tall * 0.79, h: tall }, ink, {
    left: 16,
    right: 16,
    cut: tall * 0.15,
    text: 1,
  });
}
/** What it is copied to: this workstation, then the NAS. */
export function trialTracks({ w, h }: Size): [Box, Box] {
  const track = { x: w * 0.516, w: w * 0.446, h: h * 0.125 };
  return [
    { ...track, y: h * 0.58 },
    { ...track, y: h * 0.78 },
  ];
}
export interface Block {
  nas: boolean;
  /** Place in its track, from 0 to 1. */
  at: number;
  shape: Shape;
}
/** The blocks of both copies, from the second clip. */
export function blocks(size: Size, copied: boolean): Block[] {
  return trialTracks(size).flatMap((track, i) =>
    Array.from({ length: BLOCKS }, (_, n) => {
      const step = track.w / BLOCKS;
      return {
        nas: i === 1,
        at: n / BLOCKS,
        shape: shape(
          { x: track.x + n * step, y: track.y, w: step - 3, h: track.h },
          i === 1 ? 'clip-b' : 'clip-a',
          { left: 3, right: 3, fill: copied ? 1 : 0, outline: copied ? 0 : 1 },
        ),
      };
    }),
  );
}
/** Whether the card is dropped on the tracks. */
export function isOver(size: Size, at: Box): boolean {
  const [first] = trialTracks(size);
  return at.y + at.h > first.y - 20 && at.x + at.w > first.x;
}

/** Seconds of the copy of the card, and of what is still sent after it. */
export const COPY_S = 2.6;
export const SEND_S = 1.5;
export type Trial = { state: 'copying'; percent: number } | { state: 'sending' | 'safe' };

/** What Banc says of the card. Same order as for a real one: never safe before
    the second copy. */
export function trial(seconds: number): Trial {
  if (seconds < COPY_S) {
    return { state: 'copying', percent: Math.floor((Math.max(0, seconds) / COPY_S) * 100) };
  }
  return { state: seconds < COPY_S + SEND_S ? 'sending' : 'safe' };
}
/** When a block is filled, in seconds after the drop. */
export const filledAt = (block: Block) =>
  block.nas ? 0.9 + block.at * (COPY_S + SEND_S - 1.3) : 0.1 + block.at * (COPY_S - 0.4);

/** The window that opens at the end: each line of the screen takes its clips,
    which become the thin line under it. */
export function lines(rows: Box[], size: Size): Shape[] {
  const under = rows.length > 0 ? rows : [{ x: size.w / 4, y: size.h, w: size.w / 2, h: 0 }];
  const each = Math.ceil((COUNT - 1) / under.length);
  return Array.from({ length: COUNT - 1 }, (_, i) => {
    const row = under[Math.floor(i / each)]!;
    const long = row.w / each;
    return shape({ x: row.x + (i % each) * long, y: row.y + row.h - 1, w: long, h: 1 }, 'line', {
      left: 0,
      right: 0,
    });
  });
}

const STEPS: JoinStep[] = ['installing', 'starting', 'joining'];
export type StepState = { step: JoinStep; state: 'done' | 'now' | 'later' };

/** The steps to show, from those that joining went through. A step that was
    neither announced nor needed is not in the list. */
export function joinSteps(missing: boolean, seen: JoinStep[], joined: boolean): StepState[] {
  const now = seen.at(-1);
  const shown = STEPS.filter((step) => missing || step === 'joining' || seen.includes(step));
  return shown.map((step) => ({
    step,
    state: joined
      ? 'done'
      : step === now
        ? 'now'
        : now !== undefined && STEPS.indexOf(step) < STEPS.indexOf(now)
          ? 'done'
          : 'later',
  }));
}

/** Whether the first launch is staged. Only for a workstation that was never in
    a team: one that was taken out of it has other things to read. */
export function showsWelcome(now: {
  /** The screen that joins a team is due (`showsJoin`). */
  join: boolean;
  revoked: boolean;
  /** This window has already been in a team, or saw it all. */
  seen: boolean;
  /** Joined a moment ago, and still in the scenes that follow. */
  arriving: boolean;
}): boolean {
  return now.arriving || (now.join && !now.revoked && !now.seen);
}
