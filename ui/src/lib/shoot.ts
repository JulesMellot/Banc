// The page of a camera assistant: decisions only, no component. The word that
// lets someone format a card stays in `cards.ts`.
import type { FreeFile, Ingest, IngestProgress, Message, Plugged, VolumeSpace } from './agent';
import type { Project } from './api';
import { cardAnswer, cardDetail, type Answer } from './cards';
import { cardNumber } from './folders';
import { fileSize } from './manifest';
import { isSameDay } from './when';

/** A night shoot goes on after midnight. */
const NIGHT = 6 * 3600;
/** Below this many cards like those of the day, freeing space is offered. */
const FEW_CARDS = 2;
/** Beyond this, the connection is said to be slow. */
const SLOW = 2 * 3600;

const isOver = (card: Ingest) => card.state === 'safe' || card.state === 'freed';
const newestFirst = (a: Ingest, b: Ingest) => b.started_at - a.started_at;

// ---------------------------------------------------------------- the project

export interface LastShoot {
  project: number;
  /** Unix seconds. */
  at: number;
}

/**
 * The project of the day: the last one that got a card or was chosen here,
 * unless a newer one was created since. Its name is always on the page.
 */
export function shootProject(active: Project[], last: LastShoot | null): Project | null {
  const newest = [...active].sort((a, b) => b.created_at - a.created_at)[0] ?? null;
  const same = active.find((project) => project.id === last?.project);
  return same && newest && last && newest.created_at <= last.at ? same : newest;
}

// -------------------------------------------------------------------- the day

export interface ShootDay {
  day: number;
  /** In the order in which they were copied. Empty: nothing today yet. */
  cards: Ingest[];
}

/** The day of the shoot that goes on, or the next one. */
export function shootDay(cards: Ingest[], now: number, timeZone?: string): ShootDay {
  const isNow = ({ started_at: at }: Ingest) =>
    isSameDay(at, now, timeZone) || (at <= now && now - at < NIGHT);
  const today = cards.filter(isNow);
  const last = (some: Ingest[]) => Math.max(0, ...some.map((card) => card.day));
  if (today.length === 0) {
    return { day: last(cards) + 1, cards: [] };
  }
  const day = last(today);
  const own = cards.filter((card) => card.day === day);
  return { day, cards: own.sort((a, b) => a.started_at - b.started_at) };
}

/** The day before, in one line. */
export function dayBefore(cards: Ingest[], day: number): Message | null {
  const before = cards.filter((card) => card.day < day);
  if (before.length === 0) {
    return null;
  }
  const last = Math.max(...before.map((card) => card.day));
  const own = before.filter((card) => card.day === last);
  const key = own.every(isOver) ? 'today.before' : 'today.before_not_safe';
  return { key, values: { day: last, n: own.length } };
}

/**
 * The cards that someone may still have in hand: the last one of each camera
 * today, and any that nobody may format yet, of any day. The newest first, so
 * that a card never moves under the eye.
 */
export function inHand(cards: Ingest[], today: ShootDay): Ingest[] {
  const last = new Map<string, Ingest>();
  for (const card of today.cards) {
    last.set(card.camera, card);
  }
  return cards.filter((card) => !isOver(card) || last.get(card.camera) === card).sort(newestFirst);
}

// ------------------------------------------------------------- what is said

/** What the card is, then why the answer is what it is. */
export function cardAbout(card: Ingest, online: boolean): Message[] {
  const size = fileSize(card.bytes);
  const what: Message =
    (card.clips ?? 0) > 0 && card.state !== 'copying'
      ? { key: 'today.what', values: { clips: card.clips!, size } }
      : { key: 'today.size', values: { size } };
  if (card.state === 'copying') {
    return [what, { key: 'today.leave_in' }];
  }
  if (card.state === 'waiting') {
    return [what, { key: online ? 'today.take_out' : 'today.take_out_offline' }];
  }
  const detail = cardDetail(card);
  return detail ? [what, detail] : [what];
}

/** While something goes on, how much of the card each side has, 0 to 1. */
export interface Lane {
  side: 'here' | 'nas';
  part: number;
}

export function cardLanes(card: Ingest, progress: IngestProgress | null): Lane[] {
  if (card.state !== 'copying' && card.state !== 'waiting') {
    return [];
  }
  const share = (bytes: number | undefined, files: number) => {
    const part =
      bytes !== undefined && card.bytes > 0 ? bytes / card.bytes : files / Math.max(card.files, 1);
    return Math.min(Math.max(part, 0), 1);
  };
  const { percent } = cardAnswer(card, progress);
  const here = card.state === 'waiting' ? 1 : (percent ?? 100) / 100;
  return [
    { side: 'here', part: here },
    { side: 'nas', part: Math.min(here, share(card.at_depot_bytes, card.at_depot)) },
  ];
}

/** Filled blocks. All of them only when nothing is missing. */
export function filled(part: number, blocks: number): number {
  return part >= 1 ? blocks : Math.max(0, Math.min(blocks - 1, Math.floor(part * blocks)));
}

/** A card that waits for the one before it. */
export const QUEUED: Answer = {
  text: { key: 'today.queued' },
  level: 'warn',
  percent: null,
};

/** Nothing is known yet of the card that is being read. */
export const READING: Answer = {
  text: { key: 'today.reading' },
  level: 'warn',
  percent: null,
};

// ----------------------------------------------------------------- how long

/** What still has to reach the NAS. The rushes held back do not leave. */
export function toSend(card: Ingest): number {
  if (isOver(card)) {
    return 0;
  }
  const there = card.at_depot_bytes ?? (card.bytes * card.at_depot) / Math.max(card.files, 1);
  return Math.max(0, card.bytes - there - (card.held_bytes ?? 0));
}

/** Seconds. `null`: nothing says how fast it goes. */
export function secondsFor(bytes: number, rate: number | null | undefined): number | null {
  return rate && rate > 0 ? bytes / rate : null;
}

/** How long until this card is at the NAS: those copied before it go first. */
export function sentIn(
  card: Ingest,
  cards: Ingest[],
  rate: number | null | undefined,
): number | null {
  const first = cards.filter((one) => one.started_at <= card.started_at);
  return secondsFor(
    first.reduce((sum, one) => sum + toSend(one), 0),
    rate,
  );
}

/** A moment of the copy, as this window saw it. */
export interface Mark {
  /** Milliseconds. */
  at: number;
  percent: number;
}

/** What is left of the copy, from its pace in this window. */
export function copiedIn(from: Mark | null, now: Mark | null): number | null {
  if (!from || !now || now.at - from.at < 5000 || now.percent - from.percent < 2) {
    return null;
  }
  const pace = (now.percent - from.percent) / (now.at - from.at);
  return (100 - now.percent) / pace / 1000;
}

/** "1 min", "12 min", "1 h 05", "14 h". Never less than a minute. */
export function howLong(seconds: number): Message {
  const minutes = Math.max(1, Math.round(seconds / 60));
  if (minutes >= 600) {
    return { key: 'today.hours_only', values: { h: Math.round(minutes / 60) } };
  }
  return minutes < 60
    ? { key: 'today.minutes', values: { n: minutes } }
    : {
        key: 'today.hours',
        values: { h: Math.floor(minutes / 60), m: String(minutes % 60).padStart(2, '0') },
      };
}

/** Whether the rushes will take so long that the proxies alone would help. */
export function isSlow(cards: Ingest[], rate: number | null | undefined): boolean {
  const left = secondsFor(
    cards.reduce((sum, card) => sum + toSend(card), 0),
    rate,
  );
  return left !== null && left > SLOW;
}

// ---------------------------------------------------------------- the space

/** How many more cards like those of the day fit. `null`: nothing to compare. */
export function room(space: VolumeSpace | null, cards: Ingest[]): number | null {
  const bytes = cards.reduce((sum, card) => sum + card.bytes, 0);
  return space === null || bytes === 0
    ? null
    : Math.floor(space.available / (bytes / cards.length));
}

/** Cards whose files are here and at the NAS, both proven just now. */
export const mayLeave = (cards: Ingest[]): Ingest[] =>
  cards.filter((card) => card.state === 'safe' && !card.loose);

/** Only when it helps: hardly any room left, and something to free. */
export function offersFreeing(room: number | null, cards: Ingest[]): boolean {
  return room !== null && room < FEW_CARDS && mayLeave(cards).length > 0;
}

/** Among what the agent would delete, the files of the cards that are safe. */
export function filesToFree(files: FreeFile[], cards: Ingest[]): FreeFile[] {
  const folders = mayLeave(cards).map((card) => `${card.folder}/`);
  return files.filter((file) => folders.some((folder) => file.path.startsWith(folder)));
}

// --------------------------------------------------------------- the tracks

export interface CardBlock {
  card: Ingest;
  /** Of the longest track, 0 to 1. */
  width: number;
  atNas: boolean;
}

/** The day, a track for each camera and a block for each card. */
export function dayTracks(cards: Ingest[]): { camera: string; blocks: CardBlock[] }[] {
  const cameras = [...new Set(cards.map((card) => card.camera))].sort();
  const weight = (card: Ingest) => Math.max(card.bytes, 1);
  const own = (camera: string) => cards.filter((card) => card.camera === camera);
  const total = (camera: string) => own(camera).reduce((sum, card) => sum + weight(card), 0);
  const longest = Math.max(1, ...cameras.map(total));
  return cameras.map((camera) => ({
    camera,
    blocks: own(camera).map((card) => ({
      card,
      width: weight(card) / longest,
      atNas: isOver(card),
    })),
  }));
}

/** What is written on the drawing of a card. */
export function glyph(card: Pick<Ingest, 'camera' | 'folder'>): { name: string; number: string } {
  const number = cardNumber(card.folder);
  return { name: card.camera, number: number === null ? '' : String(number).padStart(2, '0') };
}

// ------------------------------------------------------------ the main button

export type Found =
  | { what: 'copy'; cards: Plugged[] }
  /** All that is plugged in was copied before. */
  | { what: 'known'; cards: Plugged[] }
  /** No card that Banc knows: the person shows where it is. */
  | { what: 'choose' };

/** What the button does with what is plugged in. `busy`: already asked for. */
export function toCopy(plugged: Plugged[], busy: string[]): Found {
  const left = plugged.filter((card) => !card.copied && !busy.includes(card.source));
  if (left.length > 0) {
    return { what: 'copy', cards: left };
  }
  return plugged.length > 0 ? { what: 'known', cards: plugged } : { what: 'choose' };
}

/** The cards that have just become safe, since the last look. */
export function newlySafe(before: Ingest[], after: Ingest[]): Ingest[] {
  const same = (a: Ingest, b: Ingest) => a.folder === b.folder && a.source === b.source;
  return mayLeave(after).filter((card) => before.some((one) => same(one, card) && !isOver(one)));
}
