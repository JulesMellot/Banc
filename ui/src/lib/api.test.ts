import { describe, expect, it } from 'vitest';

import { ApiError, client, diagnosticsUrl, exportsOf } from './api';

function respond(status: number, body?: unknown): typeof fetch {
  return async () =>
    new Response(body === undefined ? null : JSON.stringify(body), {
      status,
      headers: { 'Content-Type': 'application/json' },
    });
}

describe('client', () => {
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
    expect(exportsOf(files)).toEqual([files[0]]);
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
