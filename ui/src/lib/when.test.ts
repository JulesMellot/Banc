import { describe, expect, it } from 'vitest';

import { dayText, whenText } from './when';

const ZONE = 'Europe/Paris';
const seconds = (iso: string) => Date.parse(iso) / 1000;
/** What a person of Paris reads at `now`, with normal spaces. */
const at = (then: string, now: string) =>
  whenText(seconds(then), seconds(now), ZONE).replaceAll('\u00a0', ' ');

describe('whenText', () => {
  // A Thursday, 13:05 in Paris.
  const now = '2026-12-24T13:05:00+01:00';

  it('says never without a date', () => {
    expect(whenText(null, seconds(now), ZONE)).toBe('jamais');
  });

  it('counts the minutes of the last hour', () => {
    expect(at('2026-12-24T13:04:30+01:00', now)).toBe("à l'instant");
    expect(at('2026-12-24T13:00:00+01:00', now)).toBe('il y a 5 min');
    expect(at('2026-12-24T12:05:01+01:00', now)).toBe('il y a 59 min');
    expect(at('2026-12-24T12:05:00+01:00', now)).toBe("aujourd'hui à 12 h 05");
  });

  it('never cuts an hour in two lines', () => {
    const text = (then: string) => whenText(seconds(then), seconds(now), ZONE);
    expect(text('2026-12-23T15:15:00+01:00')).toBe('hier à 15\u00a0h\u00a015');
    expect(text('2026-12-23T15:00:00+01:00')).toBe('hier à 15\u00a0h');
    expect(text('2026-12-24T13:00:00+01:00')).toBe('il y a 5\u00a0min');
  });

  it('names the days nearby', () => {
    expect(at('2026-12-24T00:00:00+01:00', now)).toBe("aujourd'hui à 0 h");
    expect(at('2026-12-23T23:59:00+01:00', now)).toBe('hier à 23 h 59');
    expect(at('2026-12-23T00:00:00+01:00', now)).toBe('hier à 0 h');
    expect(at('2026-12-22T18:40:00+01:00', now)).toBe('mardi à 18 h 40');
    expect(at('2026-12-18T09:00:00+01:00', now)).toBe('vendredi à 9 h');
    expect(at('2026-12-17T09:00:00+01:00', now)).toBe('le 17 décembre à 9 h');
  });

  it('looks ahead', () => {
    expect(at('2026-12-24T13:05:30+01:00', now)).toBe("aujourd'hui à 13 h 05");
    expect(at('2026-12-24T17:59:00+01:00', now)).toBe("aujourd'hui à 17 h 59");
    expect(at('2026-12-24T21:00:00+01:00', now)).toBe('ce soir à 21 h');
    expect(at('2026-12-25T00:00:00+01:00', now)).toBe('demain à 0 h');
    expect(at('2026-12-26T09:30:00+01:00', now)).toBe('samedi à 9 h 30');
  });

  it('keeps the minutes across midnight', () => {
    expect(at('2026-12-23T23:50:00+01:00', '2026-12-24T00:10:00+01:00')).toBe('il y a 20 min');
    expect(at('2026-12-23T23:00:00+01:00', '2026-12-24T00:10:00+01:00')).toBe('hier à 23 h');
  });

  it('gives the year only when it is another one', () => {
    const january = '2027-01-02T10:00:00+01:00';
    expect(at('2027-01-01T08:00:00+01:00', january)).toBe('hier à 8 h');
    expect(at('2026-12-31T08:00:00+01:00', january)).toBe('jeudi à 8 h');
    expect(at('2026-12-20T08:00:00+01:00', january)).toBe('le 20 décembre 2026 à 8 h');
    expect(at('2027-01-12T08:00:00+01:00', january)).toBe('le 12 janvier à 8 h');
  });

  it('follows the clock of the workstation, summer time included', () => {
    // 23:30 UTC is already the next day in Paris.
    expect(at('2026-07-01T23:30:00Z', '2026-07-02T10:00:00Z')).toBe("aujourd'hui à 1 h 30");
    expect(
      whenText(seconds('2026-07-01T23:30:00Z'), seconds('2026-07-02T10:00:00Z'), 'UTC'),
    ).toContain('hier');
    // The night of 25 October 2026 has 25 hours.
    expect(at('2026-10-24T23:30:00Z', '2026-10-26T00:30:00+01:00')).toBe('hier à 1 h 30');
  });
});

describe('dayText', () => {
  it('leaves the hour out', () => {
    const now = seconds('2026-12-24T13:05:00+01:00');
    const day = (iso: string) => dayText(seconds(iso), now, ZONE);
    expect(day('2026-12-24T13:04:59+01:00')).toBe("aujourd'hui");
    expect(day('2026-12-20T09:00:00+01:00')).toBe('dimanche');
    expect(day('2025-03-12T09:00:00+01:00')).toBe('le 12 mars 2025');
  });
});
