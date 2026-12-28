import { describe, expect, it } from 'vitest';

import { ApiError, client, diagnosticsUrl, exportsOf, PIECE } from './api';

function respond(status: number, body?: unknown): typeof fetch {
  return async () =>
    new Response(body === undefined ? null : JSON.stringify(body), {
      status,
      headers: { 'Content-Type': 'application/json' },
    });
}

describe('sending a large file', () => {
  const stored = { blake3: 'ab', name: 'R.zip', size: PIECE + 5, uploaded_at: 0 };
  const file = new File([new Uint8Array(PIECE + 5)], 'R.zip', { lastModified: 7 });

  /** A server that keeps count, and fails the requests it is told to. */
  function server(failing: Record<number, Response | 'cut'>) {
    let received = 0;
    let calls = 0;
    const offsets: string[] = [];
    const fetcher: typeof fetch = async (input, init) => {
      calls += 1;
      const failure = failing[calls];
      if (failure === 'cut') throw new TypeError('network');
      if (failure) return failure.clone();
      if (init?.method === 'PUT') {
        const query = new URL(String(input), 'http://x').searchParams;
        offsets.push(query.get('offset') ?? '');
        received += (init.body as Blob).size;
      }
      const whole = received === stored.size ? stored : null;
      return new Response(JSON.stringify({ id: 'u', received, file: whole }));
    };
    return { fetcher, offsets, calls: () => calls };
  }

  it('goes in pieces and carries on after a cut', async () => {
    const pauses: number[] = [];
    const seen: number[] = [];
    const { fetcher, offsets } = server({
      3: 'cut',
      4: new Response('gateway', { status: 502 }),
    });
    const api = client(fetcher, async (ms) => void pauses.push(ms));
    const answer = await api.uploadPackageFile(file, (received) => seen.push(received));
    expect(answer).toEqual(stored);
    expect(offsets).toEqual(['0', String(PIECE)]);
    expect(seen).toEqual([0, PIECE, PIECE]);
    expect(pauses).toEqual([2000, 4000]);
  });

  it('stops at once when waiting changes nothing', async () => {
    const full = new Response(JSON.stringify({ error: 'server_full' }), { status: 507 });
    const { fetcher, calls } = server({ 1: full });
    const sending = client(fetcher, async () => undefined).uploadPackageFile(file);
    await expect(sending).rejects.toMatchObject({ code: 'server_full' });
    expect(calls()).toBe(1);
  });

  it('gives up in the end', async () => {
    let calls = 0;
    const fetcher: typeof fetch = async () => {
      calls += 1;
      throw new TypeError('network');
    };
    const sending = client(fetcher, async () => undefined).uploadPackageFile(file);
    await expect(sending).rejects.toMatchObject({ code: 'network' });
    expect(calls).toBe(9);
  });
});

describe('client', () => {
  it('queues the confirmed server version for exactly the selected depots', async () => {
    const calls: [string, string | undefined, unknown][] = [];
    const api = client(async (url, init) => {
      calls.push([String(url), init?.method, init?.body]);
      return init?.method === 'GET'
        ? new Response(JSON.stringify({ target: '1.2.3', depots: [] }))
        : new Response(null, { status: 204 });
    });
    const { target } = await api.depotUpdates();
    await api.updateDepots([2, 7], target);
    expect(calls).toEqual([
      ['/api/v1/admin/depot-updates', 'GET', undefined],
      [
        '/api/v1/admin/depot-updates',
        'POST',
        JSON.stringify({ machines: [2, 7], target: '1.2.3' }),
      ],
    ]);
  });

  it('sends JSON and returns the answer', async () => {
    let seen: RequestInit | undefined;
    const fetcher: typeof fetch = async (_input, init) => {
      seen = init;
      return new Response(JSON.stringify({ id: 1, name: 'jules' }), { status: 200 });
    };
    const admin = await client(fetcher).login('jules', 'secret password');
    expect(admin).toEqual({ id: 1, name: 'jules' });
    expect(seen?.method).toBe('POST');
    expect(seen?.headers).toEqual({ 'Content-Type': 'application/json' });
    expect(JSON.parse(String(seen?.body))).toEqual({ name: 'jules', password: 'secret password' });
  });

  it('sends the one-time code once it is asked for', async () => {
    let seen: RequestInit | undefined;
    const fetcher: typeof fetch = async (_input, init) => {
      seen = init;
      return new Response(JSON.stringify({ id: 1, name: 'jules' }), { status: 200 });
    };
    await client(fetcher).login('jules', 'secret password', '123456');
    expect(JSON.parse(String(seen?.body))).toEqual({
      name: 'jules',
      password: 'secret password',
      code: '123456',
    });
  });

  it('changes the password, with a code only when there is one', async () => {
    const seen: unknown[] = [];
    const fetcher: typeof fetch = async (input, init) => {
      seen.push([String(input), JSON.parse(String(init?.body))]);
      return new Response(null, { status: 204 });
    };
    const path = '/api/v1/admin/password';
    await client(fetcher).changePassword('before', 'after');
    await client(fetcher).changePassword('before', 'after', '123456');
    expect(seen).toEqual([
      [path, { password: 'before', new_password: 'after' }],
      [path, { password: 'before', new_password: 'after', code: '123456' }],
    ]);
  });

  it('keeps the webhook address it already has when none is typed', async () => {
    const seen: [string, unknown][] = [];
    const fetcher: typeof fetch = async (input, init) => {
      seen.push([`${init?.method} ${String(input)}`, JSON.parse(String(init?.body))]);
      return new Response(init?.method === 'PUT' ? 'null' : null, {
        status: init?.method === 'PUT' ? 200 : 204,
      });
    };
    const api = client(fetcher);
    await api.saveWebhook({ service: 'slack', names: false });
    await api.testWebhook({ service: 'ntfy', url: 'https://ntfy.sh/a' });
    expect(seen).toEqual([
      ['PUT /api/v1/admin/webhook', { service: 'slack', names: false }],
      ['POST /api/v1/admin/webhook/test', { service: 'ntfy', url: 'https://ntfy.sh/a' }],
    ]);
  });

  it('returns nothing for 204', async () => {
    await expect(client(respond(204)).revokeMachine(3)).resolves.toBeUndefined();
  });

  it('turns an error answer into an ApiError with its code', async () => {
    const api = client(respond(403, { error: 'invite_used', message: 'invitation already used' }));
    const error = await api.machines().catch((e: unknown) => e);
    expect(error).toBeInstanceOf(ApiError);
    expect((error as ApiError).status).toBe(403);
    expect((error as ApiError).code).toBe('invite_used');
  });

  it('writes a path of a project in one piece', async () => {
    const asked: string[] = [];
    const fetcher: typeof fetch = async (input) => {
      asked.push(String(input));
      return new Response(JSON.stringify({ files: [], revisions: [] }));
    };
    await client(fetcher).projectFiles(3, 'logo & co', true, 12);
    await client(fetcher).fileHistory(3, 'Audio/Été #1.wav', null);
    expect(asked).toEqual([
      '/api/v1/admin/projects/3/files?search=logo+%26+co&retired=true&before=12',
      '/api/v1/admin/projects/3/history?path=Audio%2F%C3%89t%C3%A9+%231.wav',
    ]);
  });

  it('keeps the files of the exports, which a search finds elsewhere too', () => {
    const file = (path: string) => ({
      path,
      size: 1,
      revision: 1,
      user: '',
      machine: '',
      published_at: 0,
      retired_at: null,
      change: 1,
    });
    const files = [file('Exports/film.mov'), file('Media/Exports/film.mov')];
    expect(exportsOf(files, 'classic')).toEqual([files[0]]);
    const numbered = [file('05_EXPORTS/film.mov'), file('04_VIDEOS/Export/film.mov')];
    expect(exportsOf(numbered, 'numbered')).toEqual([numbered[0]]);
    expect(exportsOf(numbered, 'classic')).toEqual([]);
  });

  it('reports a server that does not answer', async () => {
    const fetcher: typeof fetch = async () => {
      throw new TypeError('Failed to fetch');
    };
    const error = await client(fetcher)
      .info()
      .catch((e: unknown) => e);
    expect((error as ApiError).code).toBe('network');
  });

  it('copes with an error answer that is not JSON', async () => {
    const fetcher: typeof fetch = async () => new Response('Bad Gateway', { status: 502 });
    const error = await client(fetcher)
      .info()
      .catch((e: unknown) => e);
    expect((error as ApiError).code).toBe('unknown');
  });
});

describe('diagnostic exports', () => {
  it('exports the complete selection independently of the visible page', () => {
    const filter = { component: 'agent', machine_id: 3, level: 'error', before: 45 } as const;
    expect(diagnosticsUrl(filter)).toBe(
      '/api/v1/admin/diagnostics?machine_id=3&component=agent&level=error&before=45',
    );
    expect(diagnosticsUrl(filter, true)).toBe(
      '/api/v1/admin/diagnostics?machine_id=3&component=agent&level=error&export=true',
    );
    expect(diagnosticsUrl({}, true)).toBe('/api/v1/admin/diagnostics?export=true');
  });
});
