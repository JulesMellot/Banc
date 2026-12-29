import { describe, expect, it } from 'vitest';

import type { ManifestDraft, ManifestView } from './api';
import {
  agreement,
  blockers,
  goodToKnow,
  offloadNote,
  toAgree,
  type ArchiveStanding,
} from './archive';

const none = { files: 0, bytes: 0, names: [] };

function standing(change: Partial<ArchiveStanding> = {}): ArchiveStanding {
  return {
    waiting: none,
    missing: none,
    lost: none,
    rendering: 0,
    open: [],
    version: { state: 'not_needed' },
    on_proxies: 0,
    queued: 0,
    away: [],
    ...change,
  };
}

describe('archiving a project', () => {
  it('says what the workstations do, from what was signed', () => {
    const draft = (free_archived?: boolean): ManifestDraft => ({
      resolve: null,
      packages: [],
      limits: { free_archived },
    });
    const view = (published: ManifestDraft | null, next: ManifestDraft): ManifestView => ({
      published: published && {
        version: 1,
        published_at: 0,
        manifest: { ...published, version: 1 },
      },
      draft: next,
      changed: true,
      next_version: 2,
    });
    const key = (one: ManifestView | null) => offloadNote(one).key;
    expect(key(null)).toBe('archive.offload.by_hand');
    expect(key(view(null, draft(true)))).toBe('archive.offload.by_hand');
    expect(key(view(draft(), draft(true)))).toBe('archive.offload.by_hand');
    expect(key(view(draft(true), draft()))).toBe('archive.offload.alone');
  });

  it('has nothing to say about a project that is complete', () => {
    expect(blockers(standing())).toEqual([]);
    expect(toAgree(standing())).toEqual([]);
    expect(goodToKnow(standing())).toEqual([]);
  });

  it('says everything that has to end first', () => {
    const one = { files: 1, bytes: 10, names: ['Audio/a.wav'] };
    const notes = blockers(
      standing({ waiting: one, missing: one, rendering: 1, open: ['Léa', 'Paul'] }),
    );
    expect(notes.map((note) => note.key)).toEqual([
      'archive.waiting',
      'archive.missing',
      'archive.rendering',
      'archive.open',
    ]);
    expect(notes[0]?.names).toEqual(['Audio/a.wav']);
    expect(notes[3]?.values).toEqual({ people: 'Léa, Paul' });
  });

  it('asks before it goes without something', () => {
    const lost = { files: 2, bytes: 5, names: [] };
    const unsure = { state: 'unsure' as const, last: { number: 4, published_at: 1 } };
    expect(toAgree(standing({ lost, version: unsure })).map((one) => one.what)).toEqual([
      'lost',
      'without_version',
    ]);
    const small = toAgree(standing({ on_proxies: 3 }));
    expect(small.map((one) => one.what)).toEqual(['on_proxies']);
    expect(small[0]?.note.values).toEqual({ n: 3 });
    const key = (version: ArchiveStanding['version']) =>
      toAgree(standing({ version })).map((one) => one.note.key);
    expect(key(unsure)).toEqual(['archive.version_unsure']);
    expect(key({ state: 'unsure', last: null })).toEqual(['archive.version_none']);
    expect(key({ state: 'matches', number: 4, published_at: 1 })).toEqual([]);
  });

  it('tells about the renders and the workstations that are off', () => {
    const notes = goodToKnow(
      standing({
        queued: 2,
        away: ['Mac de Léa'],
        version: { state: 'matches', number: 4, published_at: 1 },
      }),
    );
    expect(notes.map((note) => note.key)).toEqual([
      'archive.version_matches',
      'archive.queued',
      'archive.away',
    ]);
  });
});

describe('what the server is told', () => {
  it('gives the number of lost contents that was read, and only once agreed', () => {
    const lost = { files: 2, bytes: 5, names: [] };
    const now = standing({ lost, on_proxies: 3 });
    const all = { lost: true, without_version: true, on_proxies: true };
    expect(agreement(now, all)).toEqual({ lost: 2, without_version: true, on_proxies: 3 });
    const none = { lost: false, without_version: false, on_proxies: false };
    expect(agreement(now, none)).toEqual({ lost: 0, without_version: false, on_proxies: 0 });
  });
});
