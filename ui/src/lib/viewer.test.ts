import { describe, expect, it } from 'vitest';

import vite from '../../vite.review.config.js?raw';
import html from '../review/index.html?raw';
import page from '../review/Page.svelte?raw';
import player from '../review/Player.svelte?raw';
import fr from './i18n/fr.json';
import { REVIEW_TEXTS } from './review-texts';
import { Refused, viewer } from './viewer';

const TOKEN = 'abcdefgh'.repeat(5);
const shown = { title: 'Pub', expires_at: 1, team: false, versions: [] };

/** Answers in turn, and what was asked. */
function server(...answers: [number, unknown][]) {
  const asked: [string, unknown][] = [];
  const fetcher = (path: string, init?: RequestInit) => {
    asked.push([path, init?.body ? JSON.parse(String(init.body)) : null]);
    const [status, body] = answers.shift() ?? [500, null];
    return Promise.resolve(new Response(JSON.stringify(body), { status }));
  };
  return { asked, fetcher };
}

function memory() {
  const kept = new Map<string, string>();
  return {
    kept,
    getItem: (key: string) => kept.get(key) ?? null,
    setItem: (key: string, value: string) => void kept.set(key, value),
    removeItem: (key: string) => void kept.delete(key),
  };
}

describe('opening a link', () => {
  it('keeps the view, never the token nor the password', async () => {
    const { asked, fetcher } = server([200, { view: 'v1' }], [200, shown], [200, shown]);
    const storage = memory();
    const opened = await viewer(fetcher, storage).open(TOKEN, 'secret horse');
    expect(opened).toEqual({ view: 'v1', shown });
    expect(asked[0]).toEqual(['/api/v1/review/open', { token: TOKEN, password: 'secret horse' }]);
    const kept = JSON.stringify([...storage.kept]);
    expect(kept).not.toContain(TOKEN);
    expect(kept).not.toContain('secret');
    // A reload goes straight to it.
    await viewer(fetcher, storage).open(TOKEN);
    expect(asked.at(-1)).toEqual(['/api/v1/review/v1', null]);
  });

  it('starts again when the view has closed', async () => {
    const closed: [number, unknown] = [401, { error: 'review_closed' }];
    const { asked, fetcher } = server(closed, [401, { error: 'password_required' }]);
    const storage = memory();
    storage.setItem('banc-review-abcdefgh', 'old');
    await expect(viewer(fetcher, storage).open(TOKEN)).rejects.toMatchObject({
      code: 'password_required',
    });
    expect(asked.map(([path]) => path)).toEqual(['/api/v1/review/old', '/api/v1/review/open']);
  });

  it('says why it did not open', async () => {
    for (const [status, error, code] of [
      [404, 'review_gone', 'review_gone'],
      [401, 'review_bad_password', 'review_bad_password'],
      [429, 'too_many_attempts', 'wait'],
      [500, 'internal', 'network'],
    ] as const) {
      const { fetcher } = server([status, { error }]);
      await expect(viewer(fetcher, null).open(TOKEN)).rejects.toEqual(new Refused(code));
    }
    const cut = () => Promise.reject(new TypeError('offline'));
    await expect(viewer(cut, null).open(TOKEN)).rejects.toMatchObject({ code: 'network' });
  });
});

describe('the page', () => {
  it('holds its own texts, and only those', () => {
    const used = `${page}${player}`.matchAll(/'(review\.[a-z_.0-9]+)'/g);
    const keys = [...used].map(([, key]) => key!);
    expect(keys.length).toBeGreaterThan(10);
    for (const key of keys) expect(Object.keys(fr)).toContain(key);
    for (const [, key] of `${page}${player}`.matchAll(/\bt\('([^']+)'/g)) {
      expect(key).toMatch(REVIEW_TEXTS);
    }
  });

  it('respects the policy of the server', () => {
    expect(html).not.toMatch(/<style|style=|<script>|https?:\/\//);
    // What Vite would write inside the files is refused by the policy.
    expect(vite).toContain('assetsInlineLimit: 0');
    for (const source of [page, player]) {
      expect(source).not.toContain('{@html');
      expect(source).not.toMatch(/\sstyle="/);
    }
  });
});
