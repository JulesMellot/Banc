import { describe, expect, it } from 'vitest';

import { bytesOf, feed, rangeOf, THROUGH, type Said } from './feed';
import { Route, type Way } from './route';

const SIZE = 1000;
const FILE = Uint8Array.from({ length: SIZE }, (_, at) => at % 251);

/** Gives the file in steps, then breaks if it is told to. */
function stepping(step: number, breaks = Infinity) {
  return async function* (start: number, end: number) {
    for (let at = start; at < end; at += step) {
      if (at >= breaks) throw new Error('gone');
      yield FILE.slice(at, Math.min(at + step, end));
    }
  };
}

function direct(read: Way['read']) {
  const way = {
    state: 'trying' as Way['state'],
    final: true,
    lasted: 0,
    read,
    close: () => void (way.state = 'ended'),
  };
  return way;
}

function server(step = 100) {
  const asked: string[] = [];
  const fetch = async (_: string, init: RequestInit) => {
    const headers = init.headers as Record<string, string>;
    expect(headers[THROUGH]).toBe('1');
    const range = headers.range ?? '';
    asked.push(range);
    const [start = 0, end = 0] = /^bytes=(\d+)-(\d+)$/.exec(range)!.slice(1).map(Number);
    const steps = stepping(step)(start, end + 1);
    const body = new ReadableStream<Uint8Array>({
      async pull(controller) {
        const { done, value } = await steps.next();
        if (done) controller.close();
        else controller.enqueue(value);
      },
    });
    return new Response(body as BodyInit, { status: 206 });
  };
  return { asked, fetch };
}

async function all(bytes: AsyncIterable<Uint8Array>, each: () => void = () => undefined) {
  const got: number[] = [];
  for await (const some of bytes) {
    got.push(...some);
    each();
  }
  return Uint8Array.from(got);
}

describe('a video from two ways', () => {
  it('reads a range as browsers write it', () => {
    expect(rangeOf(null, SIZE)).toEqual([0, SIZE]);
    expect(rangeOf('bytes=0-', SIZE)).toEqual([0, SIZE]);
    expect(rangeOf('bytes=10-19', SIZE)).toEqual([10, 20]);
    expect(rangeOf('bytes=10-99999', SIZE)).toEqual([10, SIZE]);
    for (const other of ['bytes=-5', 'bytes=0-1,5-6', 'bytes=1000-', 'bytes=5-4', 'lines=1-2']) {
      expect(rangeOf(other, SIZE)).toBeNull();
    }
  });

  it.each([
    [150, 203],
    // The server has begun: it gives this much before the change.
    [250, 303],
  ])('changes way between two bytes, after %i of them', async (begun, change) => {
    const from: number[] = [];
    const way = direct((start, end) => {
      from.push(start);
      return stepping(70)(start, end);
    });
    const { asked, fetch } = server();
    const route = new Route(SIZE, 1, () => way);
    let pieces = 0;
    const { signal } = new AbortController();
    const got = await all(bytesOf('/v', [3, 950], route, fetch, signal, begun), () => {
      pieces += 1;
      if (pieces === 2) way.state = 'ready';
    });
    expect(got).toEqual(FILE.slice(3, 950));
    expect(asked).toEqual(['bytes=3-949']);
    expect(from).toEqual([change]);
  });

  it('goes back to the server where the direct way stopped', async () => {
    const way = direct(stepping(70, 350));
    way.state = 'ready';
    const { asked, fetch } = server();
    const route = new Route(SIZE, 1, () => way);
    const got = await all(bytesOf('/v', [0, SIZE], route, fetch, new AbortController().signal));
    expect(got).toEqual(FILE);
    expect(asked).toEqual(['bytes=350-999']);
    expect(way.state).toBe('ended');
  });

  it('fails when the server fails too', async () => {
    const route = new Route(SIZE, 1, () => direct(stepping(1)));
    const fetch = async () => new Response(null, { status: 503 });
    const read = all(bytesOf('/v', [0, 10], route, fetch, new AbortController().signal));
    await expect(read).rejects.toThrow('no video');
  });

  it('answers the service worker piece by piece', async () => {
    const { port1, port2 } = new MessageChannel();
    const said: Said[] = [];
    let heard: () => void = () => undefined;
    port1.onmessage = ({ data }: MessageEvent<Said>) => {
      said.push(data);
      heard();
    };
    const next = (ask?: string) =>
      new Promise<void>((resolve) => {
        heard = resolve;
        if (ask) port1.postMessage(ask);
      });
    const route = new Route(SIZE, 1, () => direct(stepping(1)));
    const head = next();
    feed({ url: '/v', range: 'bytes=900-' }, port2, route, server().fetch);
    await head;
    expect(said[0]).toMatchObject({ type: 'head', status: 206 });
    expect(new Map((said[0] as { headers: [string, string][] }).headers)).toEqual(
      new Map([
        ['content-type', 'video/mp4'],
        ['accept-ranges', 'bytes'],
        ['content-length', '100'],
        ['content-range', 'bytes 900-999/1000'],
        ['cache-control', 'no-store'],
      ]),
    );
    await next('more');
    expect(said[1]).toEqual({ type: 'bytes', bytes: FILE.slice(900) });
    await next('more');
    expect(said[2]).toEqual({ type: 'end' });
    port1.close();

    // Not a video of this page any more.
    const other = new MessageChannel();
    const passed = new Promise((resolve) => {
      other.port1.onmessage = ({ data }) => resolve(data);
    });
    feed({ url: '/v', range: null }, other.port2, null);
    expect(await passed).toEqual({ type: 'pass' });
    other.port1.close();
  });
});
