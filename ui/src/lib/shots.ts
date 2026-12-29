// The clips of a shoot as its assistant looks at them: by day, the latest
// first, then by camera and card. Decisions only, no component.
import type { Ingest, Message } from './agent';
import { cardName } from './cards';
import { find, type Clip } from './find';
import { placeOf, type Layout, type Place } from './folders';

export interface ShotCard {
  folder: string;
  /** `null`: rushes that are under no camera. */
  name: Message | null;
  clips: Clip[];
}

export interface ShotDay {
  /** `null`: rushes that were put under no day, after all the others. */
  day: number | null;
  /** When its first card was copied here. */
  at: number | null;
  count: number;
  cards: ShotCard[];
}

export interface Wanted {
  typed: string;
  /** The good takes only. */
  good: boolean;
  /** The folder of one card. */
  card: string | null;
}

export const isIn = (path: string, folder: string): boolean =>
  path.toLowerCase().startsWith(`${folder.toLowerCase()}/`);

export function wantedClips(clips: Clip[], { typed, good, card }: Wanted): Clip[] {
  const some = clips.filter(
    (clip) => (!good || clip.good) && (card === null || isIn(clip.path, card)),
  );
  return typed.trim() === '' ? some : find(some, typed);
}

const byName = new Intl.Collator('en', { numeric: true }).compare;

/** Those under no camera come last. */
function byPlace(a: Place | null, b: Place | null): number {
  const last = '\uffff';
  return byName(a?.camera ?? last, b?.camera ?? last) || byName(a?.folder ?? '', b?.folder ?? '');
}

export function shotDays(clips: Clip[], layout: Layout, copied: Ingest[]): ShotDay[] {
  const days = new Map<number | null, Map<string, { place: Place | null; clips: Clip[] }>>();
  for (const clip of clips) {
    const place = placeOf(layout, clip.path);
    const day = place?.day ?? null;
    const cards = days.get(day) ?? new Map<string, { place: Place | null; clips: Clip[] }>();
    days.set(day, cards);
    const folder = place?.folder ?? '';
    const card = cards.get(folder);
    if (card) {
      card.clips.push(clip);
    } else {
      cards.set(folder, { place, clips: [clip] });
    }
  }
  return [...days]
    .sort(([a], [b]) => (b ?? -1) - (a ?? -1))
    .map(([day, cards]) => {
      const starts = copied.filter((card) => card.day === day).map((card) => card.started_at);
      const sorted = [...cards].sort(([, a], [, b]) => byPlace(a.place, b.place));
      return {
        day,
        at: starts.length > 0 ? Math.min(...starts) : null,
        count: sorted.reduce((sum, [, card]) => sum + card.clips.length, 0),
        cards: sorted.map(([folder, { place, clips }]) => ({
          folder,
          name: place?.camera == null ? null : cardName({ camera: place.camera, folder }),
          clips: clips.sort((a, b) => byName(a.path, b.path)),
        })),
      };
    });
}

/** What is said under its name: the note, or else what tells it from the
 * next one. Only what is known. */
export function shotLine(clip: Clip, mark: string): string {
  if (clip.note !== '') {
    return clip.note;
  }
  const { timecode, focal_length: focal, f_stop: f, t_stop: stop, iso } = clip.facts;
  const number = (value: number) => String(Math.round(value * 10) / 10).replace('.', mark);
  const said = [
    timecode?.slice(0, 5),
    focal !== undefined && `${number(focal)} mm`,
    stop !== undefined ? `T${number(stop)}` : f !== undefined && `f/${number(f)}`,
    focal === undefined && iso !== undefined && `${iso} ISO`,
  ];
  return said.filter(Boolean).join(', ');
}

/** Without its extension: every clip of a card has the same one. */
export const shotName = (path: string): string => {
  const name = path.slice(path.lastIndexOf('/') + 1);
  return name.replace(/\.[^.]+$/, '') || name;
};

/** The clip before and the one after, in the order in which they are shown. */
export function around(
  days: ShotDay[],
  path: string,
): { before: Clip | null; clip: Clip | null; after: Clip | null } {
  const all = days.flatMap((day) => day.cards.flatMap((card) => card.clips));
  const index = all.findIndex((clip) => clip.path === path);
  const at = (place: number) => (index < 0 ? null : (all[place] ?? null));
  return { before: at(index - 1), clip: at(index), after: at(index + 1) };
}

/** Of a tile, as `ClipTile.svelte` draws it. */
export const TILE = { least: 172, across: 12, down: 16, text: 46 };

/** The height that the clips of a card will take, before they are drawn: the
 * page does not move when one jumps to a day. */
export function gridHeight(clips: number, width: number): number {
  const columns = Math.max(1, Math.floor((width + TILE.across) / (TILE.least + TILE.across)));
  const tile = (width - TILE.across * (columns - 1)) / columns;
  const rows = Math.ceil(clips / columns);
  return Math.round(rows * ((tile * 9) / 16 + TILE.text) + (rows - 1) * TILE.down);
}
