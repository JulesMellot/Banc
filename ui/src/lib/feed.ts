/** Gives a video to the browser from two ways, without a cut between them.
 *
 * The service worker hands each request of the `<video>` over to the page
 * (`ui/src/review/worker.ts`). The page answers with bytes: from the server,
 * as if nothing stood between, and from the depot as soon as it can be
 * reached. The change happens between two bytes, both ways. */
import type { Route } from './route';

/** Says to the service worker: this request is for the server. */
export const THROUGH = 'x-banc-through';
/** The worker is one file, which can only import types: it writes the name
 * again, and this holds the two together. */
export type Through = typeof THROUGH;

export interface Asked {
  url: string;
  range: string | null;
}

export type Said =
  | { type: 'head'; status: number; headers: [string, string][] }
  | { type: 'bytes'; bytes: Uint8Array<ArrayBuffer> }
  | { type: 'end' }
  | { type: 'failed' }
  /** Not for the page: the server answers. */
  | { type: 'pass' };

/** The range asked, for a file of this size. One that says nothing clear is
 * left to the server. */
export function rangeOf(header: string | null, size: number): [number, number] | null {
  const parts = /^bytes=(\d+)-(\d*)$/.exec(header ?? 'bytes=0-');
  if (!parts) return null;
  const start = Number(parts[1]);
  const end = parts[2] === '' ? size : Math.min(Number(parts[2]) + 1, size);
  return start < end ? [start, end] : null;
}

/** What the server has begun, it goes on with for this many seconds of the
 * video: a change costs a round trip, and someone may wait for the picture. A
 * browser shows the first one with about one second. */
const BEGUN = 2;

type Fetch = (url: string, init: RequestInit) => Promise<Response>;

async function* fromServer(
  url: string,
  [start, end]: [number, number],
  fetch: Fetch,
  signal: AbortSignal,
): AsyncGenerator<Uint8Array> {
  const stop = new AbortController();
  const leave = () => stop.abort();
  signal.addEventListener('abort', leave);
  try {
    signal.throwIfAborted();
    const response = await fetch(url, {
      headers: { range: `bytes=${start}-${end - 1}`, [THROUGH]: '1' },
      signal: stop.signal,
    });
    if (response.status !== 206 || !response.body) throw new Error('no video');
    const reader = response.body.getReader();
    for (;;) {
      const { done, value } = await reader.read();
      if (done) return;
      yield value;
    }
  } finally {
    signal.removeEventListener('abort', leave);
    stop.abort();
  }
}

/** The bytes, from whichever way is there. */
export async function* bytesOf(
  url: string,
  [start, end]: [number, number],
  route: Route,
  fetch: Fetch,
  signal: AbortSignal,
  begun = BEGUN * route.need,
): AsyncGenerator<Uint8Array> {
  let at = start;
  while (at < end) {
    const direct = route.now();
    const from = at;
    const bytes = direct
      ? route.direct.of(direct.read(at, end))
      : route.server.of(fromServer(url, [at, end], fetch, signal));
    try {
      for await (const some of bytes) {
        at += some.length;
        yield some;
        const now = route.now();
        if (now !== direct && (direct || at - from >= begun)) break;
      }
      if (at === from) throw new Error('cut short');
    } catch (error) {
      // The server goes on from there. Without it there is no video.
      if (!direct) throw error;
      direct.close();
    }
  }
}

/** Answers one request that the service worker handed over. It asks for each
 * piece with a message, and says `stop` when the browser needs no more. */
export function feed(
  { url, range }: Asked,
  port: MessagePort,
  route: Route | null,
  fetch: Fetch = (url, init) => globalThis.fetch(url, init),
) {
  const say = (said: Said, moved: Transferable[] = []) => port.postMessage(said, moved);
  const wanted = route && rangeOf(range, route.size);
  if (!route || !wanted) {
    say({ type: 'pass' });
    port.close();
    return;
  }
  const [start, end] = wanted;
  const stop = new AbortController();
  const bytes = bytesOf(url, wanted, route, fetch, stop.signal);
  port.onmessage = async ({ data }) => {
    if (data === 'stop') {
      stop.abort();
      port.close();
      void bytes.return(undefined).catch(() => undefined);
      return;
    }
    try {
      const { done, value } = await bytes.next();
      if (done) {
        say({ type: 'end' });
        return;
      }
      // Its own memory, which goes to the service worker without a copy.
      const own = value.byteLength === value.buffer.byteLength ? value : value.slice();
      say({ type: 'bytes', bytes: own as Uint8Array<ArrayBuffer> }, [own.buffer as ArrayBuffer]);
    } catch {
      say({ type: 'failed' });
    }
  };
  say({
    type: 'head',
    status: range === null ? 200 : 206,
    headers: [
      ['content-type', 'video/mp4'],
      ['accept-ranges', 'bytes'],
      ['content-length', String(end - start)],
      ...(range === null
        ? []
        : ([['content-range', `bytes ${start}-${end - 1}/${route.size}`]] as [string, string][])),
      // Nothing of the video stays on this computer.
      ['cache-control', 'no-store'],
    ],
  });
}
