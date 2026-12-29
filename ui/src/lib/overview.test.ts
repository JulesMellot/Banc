import { describe, expect, it } from 'vitest';

import type {
  BackupStatus,
  Machine,
  MachinePackages,
  ManifestView,
  PackageState,
  Safety,
} from './api';
import { activeMachines, attention, behindOf, share, verdict } from './overview';

function machine(id: number, name: string, revoked = false): Machine {
  return {
    id,
    name,
    public_key: `key${id}`,
    os: 'macos',
    arch: 'aarch64',
    role: 'workstation',
    user_name: 'Camille',
    person_role: 'editor',
    enrolled_at: 0,
    last_seen_at: 0,
    agent_version: '0.1.0',
    os_version: null,
    hostname: null,
    resolve: null,
    revoked_at: revoked ? 1 : null,
    online: true,
  };
}

function line(
  id: number,
  version: number | null,
  states: Record<string, PackageState>,
  extra: Partial<MachinePackages['report']> = {},
): MachinePackages {
  return {
    machine_id: id,
    reported_at: 0,
    report: {
      manifest_version: version,
      refused: null,
      resolve_mismatch: false,
      resolve_required: null,
      packages: Object.entries(states).map(([pkg, state]) => ({
        id: pkg,
        version: null,
        state,
        error: state === 'failed' ? 'exit 1' : null,
        instructions: null,
      })),
      ...extra,
    },
  };
}

function view(published: number | null, changed = false): ManifestView {
  return {
    published:
      published === null
        ? null
        : {
            version: published,
            published_at: 0,
            manifest: { version: published, resolve: null, packages: [] },
          },
    draft: { resolve: null, packages: [] },
    changed,
    next_version: (published ?? 0) + 1,
  };
}

function backups(change: Partial<BackupStatus> = {}): BackupStatus {
  return {
    alert: null,
    last_good: { made_at: 0, library: { state: 'off' } },
    busy: false,
    failed_at: null,
    depots: [{ name: 'nas', connected: true, refusal: null }],
    keys: [],
    checks: { files: 0, never: 0, oldest: null },
    damaged: [],
    ...change,
  };
}

describe('attention', () => {
  it('has nothing to say about a machine in step', () => {
    const items = attention([machine(1, 'A')], [line(1, 3, { a: 'installed' })], view(3), true);
    expect(items).toEqual([]);
  });

  it('asks for the admin key first', () => {
    const items = attention([], [], view(null, true), false);
    expect(items.map((item) => item.kind)).toEqual(['no_admin_key', 'unpublished']);
  });

  it('lists failures before manual steps', () => {
    const items = attention(
      [machine(1, 'A'), machine(2, 'B')],
      [line(1, 3, { a: 'manual' }), line(2, 3, { a: 'failed' })],
      view(3),
      true,
    );
    expect(items).toEqual([
      { kind: 'failed', severity: 'bad', machine: 'B', package: 'a', error: 'exit 1' },
      { kind: 'manual', severity: 'warn', machine: 'A', package: 'a' },
    ]);
  });

  it('reports a refused manifest and a wrong Resolve', () => {
    const items = attention(
      [machine(1, 'A')],
      [
        line(
          1,
          3,
          {},
          { refused: 'bad signature', resolve_mismatch: true, resolve_required: '20.2' },
        ),
      ],
      view(3),
      true,
    );
    expect(items.map((item) => item.kind)).toEqual(['refused', 'resolve_mismatch']);
  });

  it('names the workstations too old for the numbered folders', () => {
    const old = { ...machine(1, 'A'), numbered_folders: false };
    const machines: Machine[] = [
      old,
      { ...machine(2, 'B'), numbered_folders: true },
      // An older server says nothing, and a NAS needs no folders.
      machine(3, 'C'),
      { ...old, id: 4, name: 'NAS', role: 'depot' },
      { ...old, id: 5, name: 'new', last_seen_at: null },
      { ...old, id: 6, name: 'gone', revoked_at: 1 },
    ];
    expect(behindOf(machines)).toEqual([{ user: 'Camille', machine: 'A' }]);
    const items = (hasNumbered: boolean) =>
      attention(machines, [], view(3), true, null, undefined, null, hasNumbered);
    expect(items(false)).toEqual([]);
    expect(items(true)).toEqual([{ kind: 'old_folders', severity: 'warn', machine: 'A' }]);
  });

  it('warns about the backups, but asks for the admin key alone', () => {
    const kinds = (change: Partial<BackupStatus>, hasKey = true) =>
      attention([], [], view(3), hasKey, backups(change)).map((item) => item.kind);
    expect(kinds({})).toEqual([]);
    expect(kinds({ alert: 'no_depot' })).toEqual(['backup_none']);
    expect(kinds({ alert: 'never' })).toEqual(['backup_never']);
    expect(kinds({ alert: 'late' })).toEqual(['backup_late']);
    expect(kinds({ alert: 'no_admin_key' }, false)).toEqual(['no_admin_key']);
    expect(kinds({ last_good: { made_at: 0, library: { state: 'missing' } } })).toEqual([
      'backup_library',
    ]);
  });

  it('counts the damaged files that nobody else has', () => {
    const file = { found_at: 0, depot: 'nas', project: 'Film', path: 'a.wav' };
    const damaged = [
      { ...file, elsewhere: false },
      { ...file, elsewhere: true },
    ];
    expect(attention([], [], view(3), true, backups({ damaged }))).toEqual([
      { kind: 'damaged', severity: 'bad', count: 1 },
    ]);
    const repairing = backups({ damaged: [{ ...file, elsewhere: true }] });
    expect(attention([], [], view(3), true, repairing)).toEqual([]);
  });

  it('says a machine is behind only when nothing worse is known', () => {
    const behind = attention([machine(1, 'A')], [line(1, 2, {})], view(3), true);
    expect(behind).toEqual([{ kind: 'behind', severity: 'warn', machine: 'A', version: 2 }]);
    const failed = attention([machine(1, 'A')], [line(1, 2, { a: 'failed' })], view(3), true);
    expect(failed.map((item) => item.kind)).toEqual(['failed']);
  });

  it('ignores revoked machines and machines that never reported', () => {
    const machines = [machine(1, 'A', true), machine(2, 'B')];
    expect(activeMachines(machines).map((item) => item.name)).toEqual(['B']);
    expect(attention(machines, [line(1, 1, { a: 'failed' })], view(3), true)).toEqual([]);
  });
});

function copies(
  change: Partial<Safety['total']> = {},
  states: Partial<Safety['machines'][0]>[] = [],
): Safety {
  const total = {
    files: 10,
    originals: 5,
    copies: [0, 5, 5, 0] as [number, number, number, number],
    alone: 0,
    alone_originals: 0,
    offloaded: 0,
    unsure: 0,
    damaged: 0,
    missing: 0,
    ...change,
  };
  const machines = states.map((state, index) => ({
    id: index + 1,
    silent: false,
    storage: null,
    low: false,
    alone: 0,
    offloaded: 0,
    ...state,
  }));
  return { total, projects: [], files: [], next: null, machines };
}

describe('verdict', () => {
  const nas: Machine = { ...machine(1, 'NAS'), role: 'depot' };
  const about = (safety?: Safety | null, change: Partial<BackupStatus> = {}) =>
    verdict(attention([nas, machine(2, 'B')], [], view(3), true, backups(change), safety));

  it('is no only when everything is known and safe', () => {
    expect(about(copies())).toEqual({ answer: 'no', why: [], others: [] });
    expect(about(null).answer).toBe('unknown');
    expect(about(copies({ unsure: 1 })).answer).toBe('unknown');
    expect(about(copies({}, [{ silent: true }])).why).toEqual([
      { kind: 'depot_silent', severity: 'bad', machine: 'NAS' },
    ]);
    expect(about(copies({}, [{ silent: true }])).answer).toBe('unknown');
  });

  it('is yes for a file in one place, a lost one, or a server without backup', () => {
    const kinds = (safety: Safety) => about(safety).why.map((item) => item.kind);
    expect(kinds(copies({ alone: 3, alone_originals: 3 }))).toEqual(['rush_alone']);
    expect(about(copies({ alone: 5, alone_originals: 3, unsure: 1, missing: 1 })).why).toEqual([
      { kind: 'missing', severity: 'bad', count: 1 },
      { kind: 'rush_alone', severity: 'bad', count: 3 },
      { kind: 'alone', severity: 'bad', count: 2 },
      { kind: 'unsure', severity: 'warn', count: 1 },
    ]);
    for (const alert of ['no_depot', 'never', 'late'] as const) {
      expect(about(copies(), { alert }).answer).toBe('yes');
      // Whatever is not known besides.
      expect(about(null, { alert }).answer).toBe('yes');
    }
    expect(verdict(attention([], [], null, false, null, copies())).answer).toBe('yes');
  });

  it('is not changed by the rushes left to the NAS on purpose', () => {
    expect(about(copies({ offloaded: 40 }))).toEqual({ answer: 'no', why: [], others: [] });
    const both = about(copies({ offloaded: 40, alone: 1, alone_originals: 1 }));
    expect(both.why).toEqual([{ kind: 'rush_alone', severity: 'bad', count: 1 }]);
  });

  it('tells a full or unplugged disk without calling it a loss', () => {
    const missing = { missing: true, available: 0, total: 0 };
    const found = about(copies({}, [{ low: true }, { storage: missing, silent: true }]));
    expect(found.answer).toBe('no');
    expect(found.others).toEqual([
      { kind: 'space_low', severity: 'bad', machine: 'NAS' },
      { kind: 'disk_missing', severity: 'warn', machine: 'B' },
    ]);
  });
});

describe('share', () => {
  it('never hides a small part', () => {
    expect(share(0, 0)).toBe('0 %');
    expect(share(0, 10)).toBe('0 %');
    expect(share(1, 1000)).toBe('< 1 %');
    expect(share(999, 1000)).toBe('> 99 %');
    expect(share(10, 10)).toBe('100 %');
    expect(share(1, 3)).toBe('33 %');
  });
});

describe('a server older than the workstations', () => {
  const at = (id: number, name: string, version: string, revoked = false): Machine => ({
    ...machine(id, name, revoked),
    agent_version: version,
  });
  const said = (version: string, machines: Machine[]) =>
    attention(machines, [], null, true, null, undefined, {
      version,
      revision: null,
      built_at: null,
    });

  it('names the machine with the newest version, by numbers and not by letters', () => {
    const items = said('0.9.0', [at(1, 'A', '0.9.1'), at(2, 'B', '0.22.0'), at(3, 'C', '0.8.0')]);
    expect(items).toEqual([
      { kind: 'server_older', severity: 'warn', version: '0.9.0', machine: 'B', newer: '0.22.0' },
    ]);
    expect(verdict(items).answer).toBe('no');
  });

  it('says nothing when it is not older, or when nobody can tell', () => {
    expect(said('0.22.0', [at(1, 'A', '0.22.0'), at(2, 'B', '0.21.1')])).toEqual([]);
    expect(said('0.22.0', [at(1, 'A', '0.23.0', true)])).toEqual([]);
    expect(said('0.0.0', [at(1, 'A', '0.22.0')])).toEqual([]);
    expect(said('0.22.0', [at(1, 'A', 'unknown')])).toEqual([]);
  });
});
