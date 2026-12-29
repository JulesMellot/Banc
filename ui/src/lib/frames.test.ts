import { describe, expect, it } from 'vitest';

import { frameAt, lengthText, rateText, timeCode, timeOf, type Clock, type Rate } from './frames';

const clock = (rate: Rate, more: Partial<Clock> = {}): Clock => ({
  rate,
  frames: 1_000_000,
  start_frame: null,
  drop_frame: false,
  ...more,
});

describe('frames', () => {
  it('finds the frame it went to, at every rate', () => {
    for (const rate of [
      [24000, 1001],
      [24, 1],
      [25, 1],
      [30000, 1001],
      [60000, 1001],
    ] as const) {
      const film = clock(rate);
      for (const frame of [0, 1, 2, 999, 86_399, 431_567, 999_999]) {
        expect(frameAt(timeOf(frame, film), film)).toBe(frame);
        // The start of a frame, as a browser rounds it.
        const start = Math.floor(((frame * rate[1]) / rate[0]) * 1e6) / 1e6;
        expect(frameAt(start, film)).toBe(frame);
      }
    }
  });

  it('stays inside the video', () => {
    const film = clock([25, 1], { frames: 50 });
    expect(frameAt(-1, film)).toBe(0);
    expect(frameAt(2, film)).toBe(49);
  });

  it('writes a time code from the first frame of the file', () => {
    expect(timeCode(0, clock([25, 1]))).toBe('00:00:00:00');
    expect(timeCode(87, clock([25, 1], { start_frame: 900_000 }))).toBe('10:00:03:12');
    expect(timeCode(24, clock([24000, 1001], { start_frame: 86_400 }))).toBe('01:00:01:00');
    expect(timeCode(0, clock([50, 1], { start_frame: 24 * 3600 * 50 }))).toBe('00:00:00:00');
  });

  it('skips the numbers that drop frame skips', () => {
    const ntsc = clock([30000, 1001], { drop_frame: true });
    for (const [frame, text] of [
      [1799, '00:00:59;29'],
      [1800, '00:01:00;02'],
      [3597, '00:01:59;29'],
      [3598, '00:02:00;02'],
      [17_981, '00:09:59;29'],
      [17_982, '00:10:00;00'],
      [107_892, '01:00:00;00'],
    ] as const) {
      expect(timeCode(frame, ntsc)).toBe(text);
    }
    const double = clock([60000, 1001], { drop_frame: true });
    expect(timeCode(3599, double)).toBe('00:00:59;59');
    expect(timeCode(3600, double)).toBe('00:01:00;04');
    expect(timeCode(35_964, double)).toBe('00:10:00;00');
  });

  it('says a length and a rate in words', () => {
    expect(lengthText(clock([25, 1], { frames: 3 }))).toBe('1 s');
    expect(lengthText(clock([25, 1], { frames: 25 * 72 }))).toBe('1 min 12 s');
    expect(lengthText(clock([25, 1], { frames: 25 * 3900 }))).toBe('1 h 05');
    expect(rateText([24000, 1001])).toBe('23,976');
    expect(rateText([25, 1])).toBe('25');
  });
});
