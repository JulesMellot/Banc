// The service worker of the page of a link. It hands the requests of the
// video over to the page, which may have a direct way to the depot
// (ui/src/lib/feed.ts), and does nothing else: it keeps nothing, neither the
// video nor the page, and every other request goes on as without it.
import type { Asked, Said, Through } from '../lib/feed';

/** What this file uses of a service worker: its types and those of a page do
    not go together. */
interface Client {
  postMessage(message: unknown, moved: Transferable[]): void;
}
interface Lasting extends Event {
  waitUntil(work: Promise<unknown>): void;
}
interface Fetching extends Event {
  request: Request;
  clientId: string;
  respondWith(answer: Promise<Response>): void;
}
declare const self: {
  location: Location;
  clients: { get(id: string): Promise<Client | undefined>; claim(): Promise<void> };
  skipWaiting(): Promise<void>;
  addEventListener(name: 'install', heard: () => void): void;
  addEventListener(name: 'activate', heard: (event: Lasting) => void): void;
  addEventListener(name: 'message', heard: (event: MessageEvent<string>) => void): void;
  addEventListener(name: 'fetch', heard: (event: Fetching) => void): void;
};

const THROUGH: Through = 'x-banc-through';
/** With something after it, the address of a video is for the server: the page
    says so when this way did not play it. */
const VIDEO = /^\/api\/v1\/review\/[^/]+\/video\/\d+$/;
/** For the page to answer. Then the server does. */
const PATIENCE = 2000;

self.addEventListener('install', () => void self.skipWaiting());
self.addEventListener('activate', (event) => event.waitUntil(self.clients.claim()));
// The page says from time to time that it is there: a browser stops a service
// worker that hears nothing, and the video with it.
self.addEventListener('message', ({ data }) => {
  if (data === 'claim') void self.clients.claim();
});

self.addEventListener('fetch', (event) => {
  const { request, clientId } = event;
  const { origin, pathname, search } = new URL(request.url);
  if (
    request.method === 'GET' &&
    origin === self.location.origin &&
    VIDEO.test(pathname) &&
    search === '' &&
    !request.headers.has(THROUGH)
  ) {
    event.respondWith(answer(request, clientId));
  }
});

async function answer(request: Request, clientId: string): Promise<Response> {
  const page = await self.clients.get(clientId);
  const head = page && (await ask(page, request));
  return head ?? fetch(request);
}

function ask(page: Client, request: Request): Promise<Response | null> {
  const { port1: port, port2: theirs } = new MessageChannel();
  let body: ReadableStreamDefaultController<Uint8Array> | null = null;
  let given: (() => void) | null = null;
  const stream = new ReadableStream<Uint8Array>(
    {
      start: (controller) => void (body = controller),
      pull: () => {
        port.postMessage('more');
        return new Promise<void>((resolve) => (given = resolve));
      },
      cancel: () => {
        port.postMessage('stop');
        port.close();
      },
    },
    { highWaterMark: 0 },
  );
  return new Promise((resolve) => {
    const late = setTimeout(() => {
      port.postMessage('stop');
      resolve(null);
    }, PATIENCE);
    port.onmessage = ({ data }: MessageEvent<Said>) => {
      clearTimeout(late);
      switch (data.type) {
        case 'pass':
          return resolve(null);
        case 'head':
          return resolve(new Response(stream, { status: data.status, headers: data.headers }));
        case 'bytes':
          body?.enqueue(data.bytes);
          return given?.();
        case 'end':
          body?.close();
          port.close();
          return given?.();
        case 'failed':
          body?.error(new Error('the video stopped'));
          port.close();
          return given?.();
      }
    };
    const asked: Asked = { url: request.url, range: request.headers.get('range') };
    page.postMessage(asked, [theirs]);
  });
}
