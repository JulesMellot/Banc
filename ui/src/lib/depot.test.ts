import { describe, expect, it } from 'vitest';

import type { Depot, DepotEntry, DepotExpected, DepotProject, DepotSpace } from './api';
import {
  absences,
  absentCount,
  bySize,
  chosen,
  completeness,
  crumbs,
  fileQuery,
  filesQuery,
  isFlat,
  joined,
  lack,
  memory,
  nearExports,
  onlyCopy,
  onlyHere,
  orderOf,
  owned,
  slices,
  sorted,
  split,
  stateLine,
  stateSays,
  usesText,
} from './depot';

const NOW = 1_800_000_000;
const GB = 1024 ** 3;
const depot = (change: Partial<Depot> = {}): Depot => ({
  id: 3,
  name: 'NAS',
  connected: true,
  last_seen_at: NOW,
  agent_version: '1.0.0',
  storage: null,
  low: false,
  silent: false,
  ...change,
});
const off = depot({ connected: false, last_seen_at: NOW - 300 });
const expected = (change: Partial<DepotExpected> = {}): DepotExpected => ({
  files: 10,
  coming: 0,
  waiting: 0,
  damaged: 0,
  missing: 0,
  unsure: 0,
  absent_bytes: 0,
  ...change,
});
const project = (id: number, bytes: DepotProject['bytes']): DepotProject => ({
  ...expected(),
  id,
  name: `P${id}`,
  archived: false,
  bytes,
});

describe('a folder next to the one of the exports', () => {
  const folder = (name: string): DepotEntry => ({
    ...expected(),
    kind: 'folder',
    name,
    bytes: 1,
    absent: 0,
    changed_at: 0,
  });

  it('is told at the top of the project and inside', () => {
    const top = [folder('Exports'), folder('Export')];
    expect(nearExports({}, '', top)).toBe('Export');
    expect(nearExports({}, '', [folder('Exports')])).toBeNull();
    expect(nearExports({}, 'Export/client', [])).toBe('Export');
    expect(nearExports({}, 'Media', top)).toBeNull();
  });

  it('is the one of the exports with numbered folders', () => {
    expect(nearExports({ layout: 'numbered' }, '', [folder('Export')])).toBeNull();
    expect(nearExports(undefined, '', [folder('Export')])).toBeNull();
  });
});

describe('what only this NAS has', () => {
  const state = { id: 3, silent: false, storage: null, low: false, alone: 0, offloaded: 0 };

  it('is said as on the first page', () => {
    expect(onlyHere(undefined)).toEqual([]);
    expect(onlyHere(state)).toEqual([]);
    expect(onlyHere({ ...state, alone: 1, offloaded: 2 })).toEqual([
      { text: "1 rush n'existe que sur ce NAS.", tone: 'bad' },
      {
        text: '2 rushes sont seulement ici, par choix. Si ce NAS tombe en panne, ils sont perdus.',
        tone: 'muted',
      },
    ]);
  });

  it('is said on the page of the file, only when the copy is here', () => {
    const holder = {
      id: 3,
      name: 'NAS',
      role: 'depot' as const,
      connected: true,
      last_seen_at: NOW,
      counts: true,
    };
    const only = (standing: Parameters<typeof onlyCopy>[0]['standing'], id = 3) =>
      onlyCopy({ standing, holders: [{ ...holder, id }] }, depot())?.tone;
    expect(only('offloaded')).toBe('muted');
    expect(only('alone')).toBe('bad');
    expect(only('alone', 1)).toBeUndefined();
    expect(only('safe')).toBeUndefined();
    expect(only(null)).toBeUndefined();
  });
});

describe('a NAS that is off', () => {
  it('only shows what it had, with the date', () => {
    expect(memory(depot(), NOW)).toBeNull();
    expect(memory(off, NOW)).toContain('il y a 5\u00a0min');
    expect(memory(depot({ connected: false, last_seen_at: null }), NOW)).toContain('jamais');
    expect(stateSays('held', off, NOW).text).toContain('il y a 5\u00a0min');
    expect(stateSays('held', depot(), NOW).text).toBe('Oui');
  });

  it('is never said to have everything', () => {
    expect(completeness(expected(), depot()).text).toContain('est au NAS');
    expect(completeness(expected(), off).text).toContain('Rien ne manquait');
    expect(completeness(expected({ unsure: 2 }), depot()).tone).toBe('warn');
    expect(completeness(expected({ files: 0 }), depot()).text).toContain('Aucun fichier');
  });

  it('is what its files wait for', () => {
    expect(stateLine('waiting', depot())?.text).toBe('Attend un poste');
    expect(stateLine('waiting', off)?.text).toBe('Attend le NAS');
    expect(stateSays('waiting', off, NOW).text).toContain('de nouveau en ligne');
    expect(absences(expected({ waiting: 1 }), false)[0]?.text).toContain('que le NAS revienne');
  });

  it('for long, does not repeat it on each line', () => {
    const silent = depot({ connected: false, silent: true });
    expect(stateLine('unsure', silent)).toBeNull();
    expect(stateLine('unsure', depot())?.tone).toBe('warn');
    expect(lack({ absent: 0, unsure: 4 }, silent)).toBeNull();
    expect(lack({ absent: 1, unsure: 4 }, silent)?.text).toBe('1 absent');
    expect(lack({ absent: 0, unsure: 4 }, depot())?.text).toBe('4 pas sûrs');
  });
});

it('says why files are absent, the worst first', () => {
  const some = expected({ coming: 6, waiting: 3, missing: 1 });
  expect(absentCount(some)).toBe(10);
  expect(absences(some, true).map((line) => line.tone)).toEqual(['bad', 'warn', '']);
  expect(stateLine('held', depot())).toBeNull();
  expect(stateLine('missing', depot())?.tone).toBe('bad');
});

it('chooses the NAS of the address, never another one instead', () => {
  const two = [depot(), depot({ id: 5 })];
  expect(chosen(two, { page: 'nas' })?.id).toBe(3);
  expect(chosen(two, { page: 'nas', depot: 5 })?.id).toBe(5);
  expect(chosen(two, { page: 'nas', depot: 9 })).toBeNull();
  expect(chosen([], { page: 'nas' })).toBeNull();
});

describe('the space', () => {
  const space: DepotSpace = {
    projects: [project(1, { original: 5, proxy: 1 }), project(2, { original: 7, past: 2 })],
    expected: expected(),
    shared: 3,
    unused: 0,
    backups: 4,
    elsewhere: null,
    checks: { files: 0, never: 0, oldest: null },
  };

  it('adds the projects up, and leaves out what takes nothing or is unknown', () => {
    const all = slices(space);
    expect(all.map((slice) => [slice.what, slice.bytes])).toEqual([
      ['original', 12],
      ['proxy', 1],
      ['past', 2],
      ['shared', 3],
      ['backups', 4],
    ]);
    expect(owned(all, 'projects')).toBe(18);
    expect(owned(all, 'banc')).toBe(4);
  });

  it('shows the largest first', () => {
    expect(bySize(space.projects).map((one) => one.id)).toEqual([2, 1]);
    expect(usesText(project(1, { proxy: GB, original: 20 * GB }))).toBe(
      'Rushes 20\u00a0Go, proxys 1\u00a0Go',
    );
  });
});

describe('a folder', () => {
  it('has a way back to each folder above', () => {
    expect(crumbs('')).toEqual([]);
    expect(crumbs('Rushes/J01')).toEqual([
      { name: 'Rushes', folder: 'Rushes' },
      { name: 'J01', folder: 'Rushes/J01' },
    ]);
    expect(split('Rushes/J01/a.mov')).toEqual({ folder: 'Rushes/J01', name: 'a.mov' });
    expect(split('a.mov')).toEqual({ folder: '', name: 'a.mov' });
  });

  it('is a list of files for a search', () => {
    expect(isFlat({ page: 'nas', project: 1, folder: 'Audio' })).toBe(false);
    expect(isFlat({ page: 'nas', project: 1, search: 'a' })).toBe(true);
    expect(isFlat({ page: 'nas', project: 1, absent: true })).toBe(true);
    expect(isFlat({ page: 'nas' })).toBe(true);
  });

  it('is sorted one way, then the other', () => {
    const route = { page: 'nas', project: 1 } as const;
    expect(orderOf(route)).toEqual({ sort: 'name', desc: false });
    expect(orderOf({ ...route, versions: true })).toEqual({ sort: 'name', desc: true });
    const large = sorted(route, 'size');
    expect(orderOf(large)).toEqual({ sort: 'size', desc: true });
    expect(orderOf(sorted(large, 'size'))).toEqual({ sort: 'size', desc: false });
    expect(orderOf(sorted(large, 'name'))).toEqual({ sort: 'name', desc: false });
    expect(orderOf(sorted(route, 'name'))).toEqual({ sort: 'name', desc: true });
    expect(orderOf(sorted(route, 'date', false))).toEqual({ sort: 'date', desc: false });
  });

  it('is asked page by page', () => {
    const query = filesQuery({ page: 'nas', project: 1, folder: 'A & B', absent: true }, 'x');
    expect(Object.fromEntries(query)).toEqual({
      sort: 'name',
      desc: 'false',
      project: '1',
      folder: 'A & B',
      absent: 'true',
      after: 'x',
    });
    const totals = { files: 2, bytes: 2, absent: 0, unsure: 0, changed_at: 0 };
    const page = { project: null, totals, entries: [{ kind: 'versions', ...totals }], next: 'x' };
    const all = joined(page as never, { ...page, totals: null, next: null } as never);
    expect([all.entries.length, all.totals, all.next]).toEqual([2, totals, null]);
  });

  it('asks for a file or for a version', () => {
    const file = fileQuery({ page: 'nas', project: 1, file: 'A & B/c.wav' });
    expect(Object.fromEntries(file)).toEqual({ project: '1', path: 'A & B/c.wav' });
    const version = fileQuery({ page: 'nas', project: 1, version: 3 });
    expect(Object.fromEntries(version)).toEqual({ project: '1', version: '3' });
  });
});
