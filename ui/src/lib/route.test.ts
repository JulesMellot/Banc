import { describe, expect, it } from 'vitest';

import { isTooSlow, Meter, Route, type Way } from './route';

/** A way that the test moves by hand. */
export class Fake implements Way {
  state: Way['state'] = 'trying';
  final = false;
  lasted = 0;
  constructor(readonly bytes: (start: number, end: number) => AsyncIterable<Uint8Array>) {}
  read(start: number, end: number) {
    return this.bytes(start, end);
  }
  close() {
    this.state = 'ended';
  }
}

function ways(need = 1000) {
  const time = { now: 0 };
  const opened: Fake[] = [];
  const open = () => {
    const way = new Fake(async function* () {});
    opened.push(way);
    return way;
  };
  return { time, opened, route: new Route(100, need, open, () => time.now) };
}

describe('the way of a video', () => {
  it('is the direct one as soon as it is ready', () => {
    const { route, opened } = ways();
    expect(opened).toHaveLength(0);
    expect(route.now()).toBeNull();
    expect(route.now()).toBeNull();
    expect(opened).toHaveLength(1);
    opened[0]!.state = 'ready';
    expect(route.now()).toBe(opened[0]!);
    route.close();
    expect(opened[0]!.state).toBe('ended');
    expect(route.now()).toBeNull();
  });

  it('tries again a few times, and only for a video that plays', () => {
    const { route, opened, time } = ways();
    for (const [pause, tries] of [
      [5000, 2],
      [30_000, 3],
      [120_000, 4],
    ] as const) {
      route.now();
      opened.at(-1)!.close();
      expect(route.now()).toBeNull();
      time.now += pause - 1;
      expect(route.now()).toBeNull();
      expect(opened).toHaveLength(tries - 1);
      time.now += 1;
      route.now();
      expect(opened).toHaveLength(tries);
    }
    opened.at(-1)!.close();
    time.now += 10_000_000;
    expect(route.now()).toBeNull();
    expect(opened).toHaveLength(4);
  });

  it('comes back after a long pause, never after a refusal', () => {
    const { route, opened, time } = ways();
    for (let i = 0; i < 10; i += 1) {
      route.now();
      Object.assign(opened.at(-1)!, { state: 'ended', lasted: 700_000 });
      route.now();
      time.now += 5000;
    }
    route.now();
    expect(opened).toHaveLength(11);
    Object.assign(opened.at(-1)!, { state: 'ended', final: true });
    time.now += 10_000_000;
    route.now();
    route.now();
    expect(opened).toHaveLength(11);
  });

  it('is left when it is too slow, if the server does better', () => {
    for (const [direct, server, slow] of [
      [null, null, false],
      [1100, null, false],
      [500, null, true],
      [500, 550, false],
      [500, 700, true],
    ] as const) {
      expect(isTooSlow(1000, direct, server)).toBe(slow);
    }
    const { route, opened } = ways();
    route.now();
    opened[0]!.state = 'ready';
    route.direct.rate = 500;
    expect(route.now()).toBeNull();
    route.server.rate = 400;
    expect(route.now()).toBe(opened[0]!);
  });
});

describe('the speed of a way', () => {
  it('counts the time that someone waits, once', async () => {
    let now = 0;
    const meter = new Meter(() => now);
    async function* slow(count: number) {
      for (let i = 0; i < count; i += 1) {
        now += 1000;
        yield new Uint8Array(5000);
      }
    }
    const bytes = meter.of(slow(9));
    for (let i = 0; i < 3; i += 1) {
      await bytes.next();
      // The browser has enough for a while.
      now += 60_000;
    }
    expect(meter.rate).toBeNull();
    await bytes.next();
    expect(meter.rate).toBe(5000);
    await bytes.return(undefined);
  });
});
