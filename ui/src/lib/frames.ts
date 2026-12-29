import { decimal } from './i18n/current.svelte';
// Frames of a video, and their names. A place in a video is always a number of
// frames: a time in seconds falls between two of them.

/** Frames per second, as a fraction: 24000/1001 is "23.976". */
export type Rate = readonly [number, number];

export interface Clock {
  rate: Rate;
  frames: number;
  /** Time code of the first frame, counted in frames. */
  start_frame: number | null;
  drop_frame: boolean;
}

const perSecond = ([num, den]: Rate) => num / den;
/** What a time code counts in one second: 24 for 23.976. */
const base = ([num, den]: Rate) => Math.ceil(num / den - 1e-9);

/** The frame on the screen at this time. */
export function frameAt(seconds: number, clock: Clock): number {
  // Browsers round the time of a frame down to the microsecond.
  const frame = Math.floor(seconds * perSecond(clock.rate) + 0.001);
  return Math.min(Math.max(frame, 0), clock.frames - 1);
}

/** The middle of a frame: its limits belong to one or the other, depending on
    the browser. */
export function timeOf(frame: number, { rate }: Clock): number {
  return (frame + 0.5) / perSecond(rate);
}

/** "10:00:03:12", or "10:00:03;12" when some numbers are skipped. */
export function timeCode(frame: number, { rate, start_frame, drop_frame }: Clock): string {
  const fps = base(rate);
  let count = frame + (start_frame ?? 0);
  if (drop_frame) {
    // The first two numbers of each minute (four at 60) do not exist, except
    // every tenth minute.
    const skipped = fps / 15;
    const minute = fps * 60 - skipped;
    const ten = minute * 10 + skipped;
    const rest = count % ten;
    count += skipped * 9 * Math.floor(count / ten);
    count += rest >= fps * 60 ? skipped * (Math.floor((rest - fps * 60) / minute) + 1) : 0;
  }
  const seconds = Math.floor(count / fps);
  const two = (value: number) => String(value).padStart(2, '0');
  const hours = two(Math.floor(seconds / 3600) % 24);
  const [minutes, left] = [two(Math.floor(seconds / 60) % 60), two(seconds % 60)];
  return `${hours}:${minutes}:${left}${drop_frame ? ';' : ':'}${two(count % fps)}`;
}

/** "1 min 12 s". */
export function lengthText({ rate, frames }: Clock): string {
  const seconds = Math.max(1, Math.round(frames / perSecond(rate)));
  const [h, min, s] = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60];
  if (h > 0) return `${h} h ${String(min).padStart(2, '0')}`;
  return min > 0 ? `${min} min ${String(s).padStart(2, '0')} s` : `${s} s`;
}

/** "23,976", "25". */
export function rateText(rate: Rate): string {
  return decimal(String(Math.round(perSecond(rate) * 1000) / 1000));
}
