// The report of a day of shooting: what the copies of the cards and the clips
// already say. Decisions only, no component. What is not known is said.
import type { Ingest, Message } from './agent';
import { cardName } from './cards';
import { clock, fileName, lengthOf, type Clip } from './find';
import { placeOf, type Layout } from './folders';
import { howLong } from './shoot';

export interface ReportCard {
  name: Message;
  clips: number;
  /** Of the clips whose length is known. */
  seconds: number;
  /** Every clip said its length. */
  whole: boolean;
  bytes: number;
  copies: Message;
  /** The NAS has proved that it has all of it. */
  atNas: boolean;
  /** `false`: another workstation copied it. */
  ours: boolean;
  list: Clip[];
}

export interface DayReport {
  day: number;
  /** When its first card was copied here. */
  at: number | null;
  cards: ReportCard[];
  clips: number;
  seconds: number;
  whole: boolean;
  bytes: number;
  /** Among the cards of this workstation. */
  atNas: number;
  ours: number;
  noted: { clip: Clip; card: Message }[];
}

/** The days that have something, the latest first. */
export function reportDays(cards: Ingest[], clips: Clip[], layout: Layout): number[] {
  const days = [
    ...cards.map((card) => card.day),
    ...clips.map((clip) => placeOf(layout, clip.path)?.day ?? null),
  ];
  return [...new Set(days.filter((day) => day !== null))].sort((a, b) => b - a);
}

/** Never "two copies" unless both were proven, as `cards.ts` says it. */
function copiesOf(card: Ingest): Message {
  switch (card.state) {
    case 'safe':
      return { key: 'report.copies.both' };
    case 'freed':
      return { key: 'report.copies.nas' };
    case 'waiting':
      return { key: (card.held ?? 0) > 0 ? 'report.copies.held' : 'report.copies.here' };
    case 'copying':
      return { key: 'report.copies.copying' };
    default:
      return { key: 'report.copies.check' };
  }
}

const sum = (values: number[]): number => values.reduce((all, one) => all + one, 0);

function measure(list: Clip[], clips: number) {
  const known = list.map((clip) => lengthOf(clip.facts)).filter((length) => length !== null);
  return { clips, seconds: sum(known), whole: known.length === clips, list };
}

export function dayReport(
  day: number,
  ingests: Ingest[],
  clips: Clip[],
  layout: Layout,
): DayReport {
  const own = ingests
    .filter((card) => card.day === day)
    .sort((a, b) => a.started_at - b.started_at);
  const folders = own.map((card) => `${card.folder}/`.toLowerCase());
  const lists: Clip[][] = own.map(() => []);
  /** Those that another workstation copied, by the folder of their card. */
  const others = new Map<string, { name: Message; list: Clip[] }>();
  for (const clip of clips) {
    const path = clip.path.toLowerCase();
    const index = folders.findIndex((folder) => path.startsWith(folder));
    if (index >= 0) {
      lists[index]!.push(clip);
      continue;
    }
    const place = placeOf(layout, clip.path);
    if (place?.day !== day) {
      continue;
    }
    const known = others.get(place.folder);
    if (known) {
      known.list.push(clip);
      continue;
    }
    const { camera, folder } = place;
    const name: Message =
      camera === null ? { key: 'report.no_camera' } : cardName({ camera, folder });
    others.set(place.folder, { name, list: [clip] });
  }
  const cards: ReportCard[] = [
    ...own.map((card, index) => ({
      ...measure(lists[index]!, card.clips ?? lists[index]!.length),
      name: cardName(card),
      bytes: card.bytes,
      copies: copiesOf(card),
      atNas: card.state === 'safe' || card.state === 'freed',
      ours: true,
    })),
    ...[...others]
      .sort(([a], [b]) => (a < b ? -1 : 1))
      .map(([, { name, list }]) => ({
        ...measure(list, list.length),
        name,
        bytes: sum(list.map((clip) => clip.size)),
        copies: { key: 'report.copies.elsewhere' } as const,
        atNas: false,
        ours: false,
      })),
  ];
  return {
    day,
    at: own[0]?.started_at ?? null,
    cards,
    clips: sum(cards.map((card) => card.clips)),
    seconds: sum(cards.map((card) => card.seconds)),
    whole: cards.every((card) => card.whole),
    bytes: sum(cards.map((card) => card.bytes)),
    atNas: cards.filter((card) => card.atNas).length,
    ours: own.length,
    noted: cards.flatMap((card) =>
      card.list
        .filter((clip) => clip.good || clip.note !== '')
        .map((clip) => ({ clip, card: card.name })),
    ),
  };
}

/** "12:34", "au moins 12:34" when a clip did not say its length. */
export function lengthText(
  { seconds, whole, clips }: Pick<ReportCard, 'seconds' | 'whole' | 'clips'>,
  say: (message: Message) => string,
  short = false,
): string {
  if (clips === 0) {
    return '';
  }
  if (seconds === 0) {
    return say({ key: 'report.unknown' });
  }
  const time = short ? clock(seconds) : say(howLong(seconds));
  return whole ? time : say({ key: 'report.at_least', values: { time } });
}

// --------------------------------------------------------------------- table

/** A spreadsheet must not run what someone wrote in a note. */
const inert = (text: string): string => (/^[=+\-@\t\r]/.test(text) ? `'${text}` : text);

const cell = (text: string, separator: string): string =>
  /["\r\n]/.test(text) || text.includes(separator) ? `"${text.replaceAll('"', '""')}"` : text;

/**
 * One line per clip, and one for a card whose clips are not known yet.
 * `mark`: the decimal mark of the language. Where it is a comma, spreadsheets
 * expect semicolons between the cells.
 */
export function reportTable(
  report: DayReport,
  say: (message: Message) => string,
  mark: string,
): string {
  const separator = mark === ',' ? ';' : ',';
  const size = (bytes: number) => (bytes / 1024 ** 3).toFixed(2).replace('.', mark);
  const heads = [
    'day',
    'card',
    'clip',
    'timecode',
    'length',
    'gigabytes',
    'copies',
    'good',
    'note',
  ];
  const lines = report.cards.flatMap((card) => {
    const line = (clip: Clip | null) => {
      const seconds = clip && lengthOf(clip.facts);
      return [
        String(report.day),
        say(card.name),
        clip ? inert(fileName(clip.path)) : '',
        clip?.facts.timecode ?? '',
        seconds === null ? '' : clock(seconds, true),
        size(clip?.size ?? card.bytes),
        say(card.copies),
        clip?.good ? say({ key: 'find.yes' }) : '',
        inert(clip?.note ?? ''),
      ];
    };
    return card.list.length === 0 ? [line(null)] : card.list.map(line);
  });
  const head = heads.map((name) => say({ key: `report.head.${name}` as Message['key'] }));
  // Spreadsheets read the accents of a file that begins with this mark.
  return `\ufeff${[head, ...lines]
    .map((line) => line.map((text) => cell(text, separator)).join(separator))
    .join('\r\n')}\r\n`;
}

/** A title that every system accepts as the name of a file. */
export const asFileName = (title: string): string =>
  title
    .replace(/[\\/:*?"<>|\p{Cc}]+/gu, ' ')
    .replace(/\s+/g, ' ')
    .trim();
