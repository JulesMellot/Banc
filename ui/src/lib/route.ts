/** Which way the video of a link comes: through the server, or straight from
 * the depot that holds it.
 *
 * The server's way always works, so the video starts with it. The direct one
 * is tried beside it, taken as soon as it is there, and left when it stops or
 * when it is too slow for this video and the server does better. */

/** What `Direct` is, for this file and its tests. */
export interface Way {
  readonly state: 'trying' | 'ready' | 'ended';
  /** It ended, and another try would end the same. */
  readonly final: boolean;
  /** For how long it was there, in milliseconds. */
  readonly lasted: number;
  read(start: number, end: number): AsyncIterable<Uint8Array>;
  close(): void;
}

type Clock = () => number;

/** Waited in all, before anything is said of a speed. */
const WINDOW = 4000;
/** Before each new try. Then the video stays with the server. */
const PAUSES = [5000, 30_000, 120_000];
/** One that held this long starts again from the first pause. */
const HELD = 60_000;

/** The speed of one way, over the time that someone waited for its bytes: a
 * browser that has enough and asks for nothing says nothing of it. */
export class Meter {
  /** Bytes per second. `null`: not known yet. */
  rate: number | null = null;
  #waiting = 0;
  #since = 0;
  #waited = 0;
  #got = 0;

  constructor(readonly clock: Clock = () => performance.now()) {}

  /** The same bytes, measured. */
  async *of(bytes: AsyncIterable<Uint8Array>): AsyncGenerator<Uint8Array> {
    const from = bytes[Symbol.asyncIterator]();
    try {
      for (;;) {
        this.#begin();
        let got = 0;
        let next: IteratorResult<Uint8Array>;
        try {
          next = await from.next();
          got = next.done ? 0 : next.value.length;
        } finally {
          this.#end(got);
        }
        if (next.done) return;
        yield next.value;
      }
    } finally {
      await from.return?.();
    }
  }

  #begin() {
    if (this.#waiting === 0) this.#since = this.clock();
    this.#waiting += 1;
  }

  #end(got: number) {
    const now = this.clock();
    this.#waiting -= 1;
    this.#waited += now - this.#since;
    this.#since = now;
    this.#got += got;
    if (this.#waited >= WINDOW) {
      this.rate = (this.#got * 1000) / this.#waited;
      [this.#waited, this.#got] = [0, 0];
    }
  }
}

/** Whether to leave the direct way for the server. `need`: what the video
 * takes as it plays. */
export function isTooSlow(need: number, direct: number | null, server: number | null): boolean {
  if (direct === null || direct >= need * 1.1) return false;
  return server === null || server > direct * 1.2;
}

/** The ways of one video. */
export class Route {
  readonly direct: Meter;
  readonly server: Meter;
  #way: Way | null = null;
  #tries = 0;
  #again = 0;
  #over = false;

  /** `open` starts a direct way. */
  constructor(
    readonly size: number,
    readonly need: number,
    readonly open: () => Way,
    readonly clock: Clock = () => performance.now(),
  ) {
    this.direct = new Meter(clock);
    this.server = new Meter(clock);
  }

  /** The direct way, if it is the one to take now. Nothing is tried while
   * nobody asks for the video. */
  now(): Way | null {
    if (this.#over) return null;
    if (this.#way?.state === 'ended') this.#ended(this.#way);
    if (this.#over) return null;
    if (!this.#way) {
      if (this.clock() < this.#again) return null;
      this.#way = this.open();
    }
    if (this.#way.state !== 'ready') return null;
    return isTooSlow(this.need, this.direct.rate, this.server.rate) ? null : this.#way;
  }

  #ended(way: Way) {
    this.#way = null;
    if (way.lasted >= HELD) this.#tries = 0;
    const pause = PAUSES[this.#tries];
    if (way.final || pause === undefined) {
      this.#over = true;
      return;
    }
    this.#tries += 1;
    this.#again = this.clock() + pause;
  }

  close() {
    this.#over = true;
    this.#way?.close();
  }
}
