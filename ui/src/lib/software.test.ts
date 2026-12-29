import { describe, expect, it } from 'vitest';

import type { Machine, MachinePackages, ManifestDraft, ManifestView, Package } from './api';
import { t } from './i18n';
import { blankBuild } from './manifest';
import {
  changes,
  changeText,
  installerPlace,
  planned,
  resolveTally,
  resolveWith,
  stationsOf,
  systemsOf,
  tally,
  usedBy,
  withoutChange,
  withoutPackage,
  withPackage,
} from './software';

const pack = (id: string, version = '1.0', change: Partial<Package> = {}): Package => ({
  id,
  version,
  required: true,
  builds: [blankBuild()],
  ...change,
});
const view = (
  before: ManifestDraft | null,
  draft: ManifestDraft,
  changed = true,
): ManifestView => ({
  published: before && { version: 3, published_at: 0, manifest: { version: 3, ...before } },
  draft,
  changed,
  next_version: 4,
});
const empty: ManifestDraft = { resolve: null, packages: [] };
const said = (one: ManifestView) =>
  changes(one).map((change) => {
    const { key, values } = changeText(change);
    return t(key, values);
  });

describe('what waits to be published', () => {
  it('names each change', () => {
    const before = { resolve: { version: '21.1' }, packages: [pack('glow'), pack('old')] };
    const draft = {
      resolve: { version: '21.2' },
      resolve_next: { at: 1, resolve: { version: '22.0' } },
      packages: [pack('glow', '1.1'), pack('titres', '1.3')],
      limits: { consolidation_ask_above_gb: 10 },
    };
    expect(said(view(before, draft))).toEqual([
      'Resolve 21.2',
      'Passage à Resolve 22.0',
      'glow 1.1',
      'titres 1.3',
      'old retiré',
      'Copie automatique',
    ]);
  });

  it('does not take what was left out for a change', () => {
    const before = { resolve: { version: '21.1' }, packages: [pack('glow')] };
    const draft = {
      resolve: { version: '21.1', builds: [], allow_downgrade: false },
      packages: [pack('glow', '1.0', { builds: [{ ...blankBuild(), detect: [] }] })],
      limits: { consolidation_ask_above_gb: null },
    };
    // The server says so all the same: it is told, without a name.
    expect(changes(view(before, draft))).toEqual([{ of: 'unknown' }]);
  });

  it('names the permission to empty the workstations, given or taken back', () => {
    const allowed = { resolve: null, packages: [], limits: { free_archived: true } };
    const refused = { ...allowed, limits: { free_archived: false } };
    expect(said(view(empty, allowed))).toEqual(['Projets archivés libérés tout seuls']);
    expect(said(view(allowed, refused))).toEqual(["Projets archivés libérés d'un clic"]);
    expect(changes(view(empty, refused))).toEqual([{ of: 'unknown' }]);
  });

  it('sees that something is given up', () => {
    const before = {
      resolve: { version: '21.1' },
      resolve_next: { at: 1, resolve: { version: '22.0' } },
      packages: [],
    };
    expect(said(view(before, empty))).toEqual([
      "Resolve 21.1 n'est plus demandé",
      'Passage à Resolve 22.0 retiré',
    ]);
  });

  it('believes the server when nothing changed', () => {
    expect(changes(view(null, { ...empty, packages: [pack('glow')] }, false))).toEqual([]);
  });
});

describe('the workstations', () => {
  const machine = (id: number, change: Partial<Machine> = {}) =>
    ({
      id,
      role: 'workstation',
      revoked_at: null,
      resolve: { version: '21.1', edition: null },
      ...change,
    }) as Machine;
  const line = (
    id: number,
    state: MachinePackages['report']['packages'][0]['state'],
    report: Partial<MachinePackages['report']> = {},
  ) =>
    ({
      machine_id: id,
      report: {
        resolve_required: '21.1',
        resolve_mismatch: false,
        packages: [{ id: 'glow', state }],
        ...report,
      },
    }) as MachinePackages;
  const team = [machine(1), machine(2), machine(3), machine(4), machine(5, { role: 'depot' })];

  it('counts neither the NAS nor a system it is not made for', () => {
    const grid = [line(1, 'installed'), line(2, 'failed'), line(3, 'unavailable')];
    expect(tally(stationsOf('glow', team, grid))).toEqual({ ready: 1, total: 3, failed: 1 });
  });

  it('only counts a workstation that spoke of this version of Resolve', () => {
    const grid = [
      line(1, 'installed'),
      line(2, 'installed', { resolve_mismatch: true }),
      line(3, 'installed', { resolve_required: '20.3' }),
    ];
    expect(resolveTally('21.1', team, grid)).toEqual({ ready: 1, total: 4, failed: 0 });
    // Nobody waits for the Resolve of a camera assistant.
    const camera = machine(6, { person_role: 'camera', resolve: null });
    expect(resolveTally('21.1', [...team, camera], grid).total).toBe(4);
  });

  it('says "all" when every system is there', () => {
    expect(systemsOf([blankBuild('linux'), blankBuild('macos')])).toEqual(['macos', 'linux']);
    const all = (['macos', 'windows', 'linux'] as const).map((os) => blankBuild(os));
    expect(systemsOf(all)).toBeNull();
  });
});

describe('the draft', () => {
  const file = { blake3: 'aa', size: 1, name: 'glow.zip' };
  const build = { ...blankBuild('windows'), file };

  it('knows who uses a file, published or not', () => {
    const stored = { ...file, uploaded_at: 0 };
    const using = { ...empty, packages: [pack('glow', '1.0', { builds: [build] })] };
    expect(usedBy(stored, view(null, using))).toBe(true);
    expect(usedBy(stored, view(using, empty))).toBe(true);
    const next = { at: 1, resolve: { version: '22.0', builds: [build] } };
    expect(usedBy(stored, view(null, { ...empty, resolve_next: next }))).toBe(true);
    expect(usedBy(stored, view(empty, empty))).toBe(false);
  });

  it('changes one software and leaves the others', () => {
    const draft = { ...empty, packages: [pack('a'), pack('b')] };
    const ids = (next: ManifestDraft) => next.packages.map((item) => item.id);
    expect(ids(withPackage(draft, pack('c'), 'a'))).toEqual(['c', 'b']);
    expect(ids(withPackage(draft, pack('c')))).toEqual(['a', 'b', 'c']);
    expect(ids(withoutPackage(draft, 'a'))).toEqual(['b']);
    expect(ids(draft)).toEqual(['a', 'b']);
  });

  it('never imposes a version by itself', () => {
    expect(installerPlace(empty, '21.1.2')).toBe('nobody_asks');
    const draft = {
      ...empty,
      resolve: { version: '21.1' },
      resolve_next: { at: 1, resolve: { version: '22.0' } },
    };
    expect(installerPlace(draft, '21.1.2')).toBe('now');
    expect(installerPlace(draft, '22.0')).toBe('next');
    expect(installerPlace(draft, '23.0')).toBe('later');
    expect(resolveWith(draft.resolve, '21.1.2', build)).toEqual({
      version: '21.1',
      builds: [build],
    });
    expect(planned(draft, build).resolve_next?.resolve).toEqual({
      version: '22.0',
      builds: [build],
    });
  });

  it('gives a plan up without a trace', () => {
    const draft = { ...empty, resolve_next: { at: 1, resolve: { version: '22.0' } } };
    expect(withoutChange(draft)).toEqual(empty);
    expect('resolve_next' in withoutChange(draft)).toBe(false);
  });
});
