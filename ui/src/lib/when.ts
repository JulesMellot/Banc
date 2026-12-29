import { locale } from './i18n/current.svelte';
// Dates as people say them, at the time of this workstation.
import { t } from './i18n';

const DAY_MS = 86_400_000;
const EVENING = 18;

/** "15 h 15" stays on one line, even on a phone. */
const unbroken = (text: string) => text.replaceAll(' ', '\u00a0');

interface Local {
  year: number;
  /** Whole days, to compare two dates: a day of 23 or 25 hours counts for one. */
  day: number;
  hour: number;
  minute: number;
}

function local(seconds: number, timeZone?: string): Local {
  const parts = new Intl.DateTimeFormat('en-US', {
    timeZone,
    hourCycle: 'h23',
    year: 'numeric',
    month: 'numeric',
    day: 'numeric',
    hour: 'numeric',
    minute: 'numeric',
  }).formatToParts(new Date(seconds * 1000));
  const read = (type: string) => Number(parts.find((part) => part.type === type)?.value);
  return {
    year: read('year'),
    day: Math.round(Date.UTC(read('year'), read('month') - 1, read('day')) / DAY_MS),
    hour: read('hour'),
    minute: read('minute'),
  };
}

/** Whether both are on the same date here. */
export function isSameDay(a: number, b: number, timeZone?: string): boolean {
  return local(a, timeZone).day === local(b, timeZone).day;
}

/** "aujourd'hui", "hier", "lundi", "le 12 mars", "le 12 mars 2025". `null`: never. */
export function dayText(at: number | null, now: number, timeZone?: string): string {
  if (at === null) {
    return t('time.never');
  }
  const [then, today] = [local(at, timeZone), local(now, timeZone)];
  const days = then.day - today.day;
  if (days === 0) {
    return t('time.today');
  }
  if (days === -1) {
    return t('time.yesterday');
  }
  if (days === 1) {
    return t('time.tomorrow');
  }
  const say = (options: Intl.DateTimeFormatOptions) =>
    new Intl.DateTimeFormat(locale(), { timeZone, ...options }).format(new Date(at * 1000));
  // Six days at most: the same weekday would be ambiguous.
  if (Math.abs(days) < 7) {
    return say({ weekday: 'long' });
  }
  const year = then.year === today.year ? undefined : 'numeric';
  return t('time.on', { date: say({ day: 'numeric', month: 'long', year }) });
}

/** "mardi 29 décembre". */
export function dateText(at: number, timeZone?: string): string {
  const options = { timeZone, weekday: 'long', day: 'numeric', month: 'long' } as const;
  return unbroken(new Intl.DateTimeFormat(locale(), options).format(new Date(at * 1000)));
}

const clockText = ({ hour, minute }: Local): string =>
  unbroken(
    minute === 0
      ? t('time.hour', { h: hour })
      : t('time.hour_minutes', { h: hour, m: String(minute).padStart(2, '0') }),
  );

/** "mardi 29 décembre à 14 h 32", for what is read another day. */
export const momentText = (at: number, timeZone?: string): string =>
  t('time.day_at', { day: dateText(at, timeZone), time: clockText(local(at, timeZone)) });

/** "il y a 5 min", "hier à 18 h 40", "ce soir à 21 h". `null`: never. */
export function whenText(at: number | null, now: number, timeZone?: string): string {
  if (at === null) {
    return t('time.never');
  }
  const ago = now - at;
  if (ago >= 0 && ago < 60) {
    return t('time.just_now');
  }
  if (ago >= 60 && ago < 3600) {
    const n = Math.floor(ago / 60);
    return t('time.minutes', { n }).replace(`${n} `, `${n}\u00a0`);
  }
  const then = local(at, timeZone);
  const tonight = ago < 0 && then.hour >= EVENING && then.day === local(now, timeZone).day;
  return t('time.day_at', {
    day: tonight ? t('time.tonight') : dayText(at, now, timeZone),
    time: clockText(then),
  });
}
