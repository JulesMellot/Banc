// The clips of a project, found while one types. The agent gives the list
// once, with the text each clip is found by. `banc_agent::project::find`
// compares the words in the same way: `crates/banc-agent/tests/find.json`
// holds both sides to the same answers.
import type { MessageKey } from './i18n';

/** What the camera wrote (`banc_proto::clip`). Any of it may be missing. */
export interface ClipFacts {
  make?: string;
  model?: string;
  reel?: string;
  clip?: string;
  scene?: string;
  take?: string;
  good_take?: boolean;
  recorded?: string;
  timecode?: string;
  frames?: number;
  rate?: Rate;
  sensor_rate?: Rate;
  width?: number;
  height?: number;
  codec?: string;
  iso?: number;
  white_balance?: number;
  tint?: number;
  shutter?: { angle?: number; speed?: number };
  f_stop?: number;
  t_stop?: number;
  focal_length?: number;
  lens?: string;
  nd?: number;
  gamma?: string;
  gamut?: string;
  lut?: string;
}

interface Rate {
  num: number;
  den: number;
}

/** The first second and the one after the last, in the day. */
type Span = [number, number];

export interface Clip {
  path: string;
  size: number;
  /** On this workstation. */
  here: boolean;
  /** The proxy that the team has. */
  proxy: string | null;
  proxy_here: boolean;
  facts: ClipFacts;
  /** A good take: a person said so, or else the camera did. */
  good: boolean;
  /** What a person wrote of it. */
  note: string;
  text: string;
  time: Span | null;
}

// ------------------------------------------------------------------ search

const DAY = 24 * 3600;

interface Word {
  texts: string[];
  time: Span | null;
}

/** Without accents nor capitals, however they were written. */
const folded = (text: string): string =>
  text
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase();

/** The clip once a person said this of it. The agent ends its text with the
 * note (`banc_agent::project::find`). */
export function noted(clip: Clip, said: { good: boolean; note: string }): Clip {
  const old = folded(clip.note);
  const text = clip.text.endsWith(old)
    ? clip.text.slice(0, clip.text.length - old.length)
    : `${clip.text} `;
  return { ...clip, ...said, text: text + folded(said.note) };
}

/** `15/8` or `15/08/2026`, as the facts write it. */
function date(word: string): string[] {
  const found = /^(\d{1,2})\/(\d{1,2})(?:\/(\d{4}))?$/.exec(word);
  if (found === null) {
    return [];
  }
  const [, day = '', month = '', year = ''] = found;
  return [`${year}-${month.padStart(2, '0')}-${day.padStart(2, '0')}`];
}

/** `10:12` is a minute, `10:12:05` or `10:12:05:12` a second. */
function span(word: string): Span | null {
  const found = /^(\d{1,2}):(\d{2})(?:[:;.](\d{2})(?:[:;.]\d{2})?)?$/.exec(word);
  if (found === null) {
    return null;
  }
  const [, hours, minutes, seconds] = found;
  const start = Number(hours) * 3600 + Number(minutes) * 60 + Number(seconds ?? 0);
  return [start, start + (seconds === undefined ? 60 : 1)];
}

export function words(typed: string): Word[] {
  return folded(typed)
    .split(/\s+/)
    .filter((word) => word !== '')
    .map((word) => ({
      // `f2,8`
      texts: [word, ...(word.includes(',') ? [word.replaceAll(',', '.')] : []), ...date(word)],
      time: span(word),
    }));
}

function isDuring(word: Span | null, clip: Span | null): boolean {
  if (word === null || clip === null) {
    return false;
  }
  // Past midnight, the clip still runs.
  return (word[0] < clip[1] && clip[0] < word[1]) || word[0] + DAY < clip[1];
}

/** The clips that have each word, in any order. */
export function find<T extends Pick<Clip, 'text' | 'time'>>(clips: T[], typed: string): T[] {
  const all = words(typed);
  return clips.filter((clip) =>
    all.every(
      (word) => word.texts.some((one) => clip.text.includes(one)) || isDuring(word.time, clip.time),
    ),
  );
}

// ----------------------------------------------------------------- to look

export const fileName = (path: string): string => path.slice(path.lastIndexOf('/') + 1);

/** The day, the camera and the card, as their folders are named. */
export const folderName = (path: string): string =>
  path
    .split('/')
    .slice(1, -1)
    .filter((folder) => folder.toLowerCase() !== 'proxy')
    .join(' / ');

const extension = (path: string): string => /\.([^./]+)$/.exec(path)?.[1]?.toLowerCase() ?? '';

/** What a web view may read. Nobody knows before it tried. */
const PLAYABLE = ['mp4', 'm4v', 'mov', 'webm'];

/** The files to try, the light one first. */
export function pictures(clip: Clip): string[] {
  const proxy = clip.proxy !== null && clip.proxy_here ? [clip.proxy] : [];
  const rush = clip.here ? [clip.path] : [];
  return [...new Set([...proxy, ...rush])].filter((path) => PLAYABLE.includes(extension(path)));
}

/** Why there is no picture. */
export function noPicture(clip: Clip): {
  key: MessageKey;
  values?: Record<string, string>;
} {
  if (pictures(clip).length > 0) {
    return { key: 'find.why.failed' };
  }
  return clip.here && !clip.proxy_here
    ? { key: 'find.why.format', values: { format: extension(clip.path).toUpperCase() } }
    : { key: clip.here || clip.proxy_here ? 'find.why.failed' : 'find.why.away' };
}

/** The file to show in the file manager: the rush, or else its proxy. */
export const fileHere = (clip: Clip): string | null =>
  clip.here ? clip.path : clip.proxy_here ? clip.proxy : null;

/** What would give a picture here, or the rush itself. */
export function toFetch(clip: Clip): { path: string; proxy: boolean } | null {
  if (clip.proxy !== null) {
    return clip.proxy_here ? null : { path: clip.proxy, proxy: true };
  }
  return clip.here ? null : { path: clip.path, proxy: false };
}

// ------------------------------------------------------------------- facts

export interface Fact {
  label: MessageKey;
  /** Put after one another. */
  parts: (string | { key: MessageKey; values: Record<string, string | number> })[];
}

const fps = (rate: Rate): number => rate.num / rate.den;

/** Seconds. `null`: the camera did not say. */
export const lengthOf = ({ frames, rate }: ClipFacts): number | null =>
  frames !== undefined && rate ? frames / fps(rate) : null;

/** `1:02:03`, or `2:03` unless `hours` are wanted. */
export function clock(seconds: number, hours = false): string {
  const whole = Math.round(seconds);
  const two = (n: number) => String(n).padStart(2, '0');
  const [h, m, s] = [Math.floor(whole / 3600), Math.floor(whole / 60) % 60, whole % 60];
  return hours || h > 0 ? `${h}:${two(m)}:${two(s)}` : `${m}:${two(s)}`;
}

/** What is known of a clip, in the order one looks for it. */
export function factLines(facts: ClipFacts, language: string): Fact[] {
  const lines: Fact[] = [];
  const number = (value: number, digits = 1) =>
    value.toLocaleString(language, { maximumFractionDigits: digits, useGrouping: false });
  const add = (name: string, ...parts: (Fact['parts'][number] | undefined | false)[]) => {
    const known = parts.filter((part) => part !== undefined && part !== false && part !== '');
    if (known.length > 0) {
      lines.push({ label: `find.fact.${name}` as MessageKey, parts: known as Fact['parts'] });
    }
  };
  const { rate, sensor_rate: filmed, shutter } = facts;
  const length = lengthOf(facts);
  // Many makers put their name in the one of the model.
  const named = facts.model?.toLowerCase().includes(facts.make?.toLowerCase() ?? '');
  add('camera', [!named && facts.make, facts.model].filter(Boolean).join(' '));
  add('scene', [facts.scene, facts.take].filter(Boolean).join(' / '));
  add('good_take', facts.good_take === true && { key: 'find.yes', values: {} });
  add('recorded', facts.recorded?.replace('T', ' '));
  add('timecode', facts.timecode);
  add('length', length !== null && clock(length));
  add(
    'picture',
    facts.width !== undefined && facts.height !== undefined && `${facts.width} × ${facts.height}`,
    rate && { key: 'find.rate', values: { rate: number(fps(rate), 3) } },
    filmed &&
      (!rate || Math.abs(fps(filmed) - fps(rate)) > 0.01) && {
        key: 'find.filmed_at',
        values: { rate: number(fps(filmed), 3) },
      },
  );
  add('codec', facts.codec);
  add('iso', facts.iso !== undefined && String(facts.iso));
  add('white_balance', facts.white_balance !== undefined && `${facts.white_balance} K`);
  add(
    'shutter',
    shutter?.angle !== undefined && `${number(shutter.angle)}°`,
    shutter?.speed !== undefined && `1/${number(shutter.speed, 0)}`,
  );
  add(
    'iris',
    facts.f_stop !== undefined && `f/${number(facts.f_stop)}`,
    facts.t_stop !== undefined && `T${number(facts.t_stop)}`,
  );
  add('focal_length', facts.focal_length !== undefined && `${number(facts.focal_length)} mm`);
  add('lens', facts.lens);
  add('nd', facts.nd !== undefined && { key: 'find.stops', values: { stops: facts.nd } });
  add('gamma', facts.gamma, facts.gamut);
  add('lut', facts.lut);
  add('reel', facts.reel);
  return lines;
}
