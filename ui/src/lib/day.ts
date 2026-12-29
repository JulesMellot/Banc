// The day that the home page tells: an invented project, the machines of a
// team, and what each of them has at a given moment. The page draws it as a
// timeline, and follows the same rule as Banc: filled is here, outlined is not.

/** One moment is a hundred positions long. Clock time runs unevenly along it. */
export const MOMENTS = ['project', 'card', 'files', 'render'] as const;
export type Moment = (typeof MOMENTS)[number];
export const LENGTH = MOMENTS.length * 100;
/** Minutes since midnight at the start of each moment, then at the end. */
const CLOCK = [9 * 60, 10 * 60, 11 * 60 + 30, 16 * 60, 18 * 60];

export const LANES = ['lea', 'paul', 'render', 'nas'] as const;
export type Lane = (typeof LANES)[number];

export type ClipName = 'project' | 'card' | 'proxies' | 'rushes' | 'grade' | 'job' | 'export';

export interface Clip {
  lane: Lane;
  name: ClipName;
  from: number;
  to: number;
}

export const CLIPS: Clip[] = [
  { lane: 'lea', name: 'project', from: 8, to: 46 },
  { lane: 'paul', name: 'project', from: 50, to: 74 },
  { lane: 'nas', name: 'project', from: 54, to: 82 },
  { lane: 'lea', name: 'card', from: 106, to: 142 },
  { lane: 'nas', name: 'card', from: 120, to: 170 },
  { lane: 'lea', name: 'proxies', from: 148, to: 188 },
  { lane: 'nas', name: 'proxies', from: 176, to: 200 },
  { lane: 'paul', name: 'proxies', from: 210, to: 236 },
  { lane: 'paul', name: 'rushes', from: 240, to: 262 },
  { lane: 'paul', name: 'grade', from: 268, to: 362 },
  { lane: 'render', name: 'job', from: 318, to: 358 },
  { lane: 'paul', name: 'export', from: 368, to: 390 },
  { lane: 'nas', name: 'export', from: 368, to: 394 },
];

/** Something that goes from one machine to another. */
export interface Travel {
  from: Lane;
  to: Lane;
  at: number;
}

export const TRAVELS: Travel[] = [
  { from: 'lea', to: 'paul', at: 50 },
  { from: 'lea', to: 'nas', at: 54 },
  { from: 'lea', to: 'nas', at: 120 },
  { from: 'lea', to: 'nas', at: 176 },
  { from: 'lea', to: 'paul', at: 210 },
  { from: 'nas', to: 'paul', at: 214 },
  { from: 'nas', to: 'paul', at: 240 },
  { from: 'paul', to: 'render', at: 318 },
  { from: 'nas', to: 'render', at: 322 },
  { from: 'render', to: 'paul', at: 368 },
  { from: 'render', to: 'nas', at: 368 },
];
const TRAVEL_LENGTH = 9;

/** From 0, not begun, to 1, over. */
export function progress(position: number, from: number, to: number): number {
  return Math.min(1, Math.max(0, (position - from) / (to - from)));
}

export const travelled = (position: number, { at }: Travel) =>
  progress(position, at, at + TRAVEL_LENGTH);

export function momentAt(position: number): Moment {
  const index = Math.min(MOMENTS.length - 1, Math.max(0, Math.floor(position / 100)));
  return MOMENTS[index]!;
}

export const startOf = (moment: Moment) => MOMENTS.indexOf(moment) * 100;

export function clockAt(position: number): { h: number; m: string } {
  const index = MOMENTS.indexOf(momentAt(position));
  const [start, end] = [CLOCK[index]!, CLOCK[index + 1]!];
  const minutes = Math.round(start + ((end - start) * (position - index * 100)) / 100);
  return { h: Math.floor(minutes / 60), m: String(minutes % 60).padStart(2, '0') };
}

/** Whose window is shown: the person that the moment is about. */
export const screenOf = (moment: Moment): 'lea' | 'paul' => (moment === 'card' ? 'lea' : 'paul');

/** What the line is about. */
export function subjectOf(line: Line): 'project' | 'card' | 'export' {
  switch (line) {
    case 'copying':
    case 'waiting':
    case 'safe':
      return 'card';
    case 'rendering':
    case 'rendered':
      return 'export';
    default:
      return 'project';
  }
}

/** The tone of its words, as in the window. */
export function toneOf(line: Line): 'ok' | 'warn' | 'muted' {
  if (line === 'safe' || line === 'rendered') return 'ok';
  return subjectOf(line) === 'project' ? 'muted' : 'warn';
}

export type TrackName = 'proxy' | 'original' | 'sound';

export interface Block {
  /** Its share of the track. */
  size: number;
  /** From 0, only elsewhere, to 1, here. */
  here: number;
}

const SIZES: Record<TrackName, number[]> = {
  proxy: [30, 24, 14, 32],
  original: [30, 24, 14, 32],
  sound: [28, 58, 14],
};

const clip = (lane: Lane, name: ClipName) =>
  CLIPS.find((one) => one.lane === lane && one.name === name)!;

/** The files of a clip arrive one after the other. */
function filled(sizes: number[], position: number, { from, to }: Clip): Block[] {
  let before = 0;
  const all = sizes.reduce((sum, size) => sum + size, 0);
  return sizes.map((size) => {
    const start = from + ((to - from) * before) / all;
    before += size;
    return { size, here: progress(position, start, from + ((to - from) * before) / all) };
  });
}

/** The media of the project on one workstation. A file nobody has yet is no block. */
export function tracksAt(
  position: number,
  screen: 'lea' | 'paul',
): { name: TrackName; blocks: Block[] }[] {
  const known = (name: ClipName, blocks: () => Block[]) =>
    position >= clip('lea', name).to ? blocks() : [];
  if (screen === 'lea') {
    const made = (name: ClipName, sizes: number[]) =>
      filled(sizes, position, clip('lea', name)).filter((block) => block.here > 0);
    return [
      { name: 'proxy', blocks: made('proxies', SIZES.proxy) },
      { name: 'original', blocks: made('card', SIZES.original) },
      { name: 'sound', blocks: made('project', SIZES.sound) },
    ];
  }
  return [
    {
      name: 'proxy',
      blocks: known('proxies', () => filled(SIZES.proxy, position, clip('paul', 'proxies'))),
    },
    {
      name: 'original',
      // Rushes come on request: Paul only asks for the first two.
      blocks: known('card', () => [
        ...filled(SIZES.original.slice(0, 2), position, clip('paul', 'rushes')),
        ...SIZES.original.slice(2).map((size) => ({ size, here: 0 })),
      ]),
    },
    {
      name: 'sound',
      blocks: known('project', () => filled(SIZES.sound, position, clip('paul', 'project'))),
    },
  ];
}

/** What the line under the tracks says: of the project, of the card or of the render. */
export type Line =
  'syncing' | 'current' | 'fetching' | 'copying' | 'waiting' | 'safe' | 'rendering' | 'rendered';

/** As the window does: a card is only safe once the NAS has all of it. */
export function lineAt(position: number): Line {
  switch (momentAt(position)) {
    case 'project':
      return position < clip('paul', 'project').to ? 'syncing' : 'current';
    case 'files':
      if (position < clip('paul', 'proxies').to) return 'syncing';
      return position < clip('paul', 'rushes').to ? 'fetching' : 'current';
    case 'card':
      if (position < clip('lea', 'card').from) return 'current';
      if (position < clip('lea', 'card').to) return 'copying';
      return position < clip('nas', 'card').to ? 'waiting' : 'safe';
    case 'render':
      if (position < clip('render', 'job').from) return 'current';
      return position < clip('paul', 'export').to ? 'rendering' : 'rendered';
  }
}
