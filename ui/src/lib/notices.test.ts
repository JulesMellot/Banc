import { describe, expect, it } from 'vitest';

import type { AgentStatus, ConsolidationAnswer } from './agent';
import type { PackageReport, Project, WorkstationReport } from './api';
import { isPlace, notices, type Situation } from './notices';

const packages = (more: Partial<WorkstationReport> = {}): WorkstationReport => ({
  manifest_version: 1,
  refused: null,
  resolve_mismatch: false,
  resolve_required: null,
  packages: [],
  ...more,
});
const status = (more: Partial<AgentStatus> = {}, role = 'workstation'): AgentStatus =>
  ({
    version: '0.16.0',
    enrollment: { machine_id: 1, machine_role: role, connection: 'connected' },
    inventory: { hostname: '', os_version: '', resolve: { edition: null, version: '21.1' } },
    packages: packages(),
    ...more,
  }) as AgentStatus;
const situation = (more: Partial<Situation> = {}): Situation => ({
  status: status(),
  appVersion: '0.16.0',
  settings: { state: 'ready' },
  library: { state: 'joined', prepared: false },
  silent: false,
  toSign: false,
  mayRender: true,
  projects: [{ id: 7, name: 'Film' } as Project],
  states: {},
  seen: {},
  imports: {},
  space: null,
  older: [],
  ...more,
});
const ids = (more: Partial<Situation>) => notices(situation(more)).map((one) => one.id);

describe('notices', () => {
  it('are silent when nothing needs a person', () => {
    expect(ids({})).toEqual([]);
  });

  it('put the most serious first', () => {
    const update = { phase: 'available' as const, version: '0.17.0', error: null };
    const volume = { state: 'missing' as const };
    const space = { available: 1, total: 100, opened: {} };
    expect(ids({ status: status({ update, volume }), space })).toEqual([
      'volume',
      'space',
      'update',
    ]);
  });

  it('give an update and an installer their button', () => {
    const update = { phase: 'available' as const, version: '0.17.0', error: null };
    const [first] = notices(situation({ status: status({ update }) }));
    expect(first?.action?.deed).toBe('install_update');
    const mismatch = packages({
      resolve_mismatch: true,
      resolve_required: '21.2',
      resolve_installer: { phase: 'ready' } as WorkstationReport['resolve_installer'],
    });
    const [resolve] = notices(situation({ status: status({ packages: mismatch }) }));
    expect(resolve?.action?.deed).toBe('install_resolve');
  });

  it('count what waits for a person among the packages', () => {
    const item = (state: string) => ({ id: state, state }) as PackageReport;
    const list = packages({ packages: [item('manual'), item('failed'), item('installed')] });
    expect(ids({ status: status({ packages: list }) })).toEqual([
      'packages_failed',
      'packages_manual',
    ]);
    const refused = packages({ refused: 'bad signature' });
    expect(notices(situation({ status: status({ packages: refused }) }))[0]?.level).toBe('bad');
  });

  it('tell a conflict until someone has seen it', () => {
    const conflicts = [{ at: 50, path: 'a', kept_as: 'b' }];
    const states = { Film: { at: 50, report: null, failed: null, conflicts } };
    expect(ids({ states })).toEqual(['conflict 7']);
    expect(ids({ states, seen: { 7: 49 } })).toEqual(['conflict 7']);
    expect(ids({ states, seen: { 7: 50 } })).toEqual([]);
  });

  it('tell an imported file that waits for an answer, and a stop', () => {
    const listed = (more: object) =>
      ({ state: 'listed', stopped: null, files: [], ...more }) as unknown as ConsolidationAnswer;
    const ask = listed({ files: [{ stage: 'ask' }] });
    expect(ids({ imports: { 7: ask } })).toEqual(['ask 7']);
    expect(ids({ imports: { 7: listed({ files: [{ stage: 'done' }] }) } })).toEqual([]);
    const stopped = listed({ stopped: { why: 'undone', project: 'Film', clip: 'a' } });
    expect(ids({ imports: { 7: stopped } })).toEqual(['stopped 7']);
  });

  it('wait before saying that Resolve does not answer', () => {
    const library = { state: 'unverified', reason: 'scripting_disabled', prepared: false } as const;
    expect(ids({ library })).toEqual([]);
    expect(ids({ library, silent: true })).toEqual(['library']);
    expect(ids({ library: { state: 'not_declared', prepared: false } })).toEqual(['library']);
  });

  it('say nothing of Resolve to a camera assistant', () => {
    const camera = {
      machine_role: 'workstation',
      person_role: 'editor',
      person_role_exact: 'camera',
      connection: 'connected',
    } as AgentStatus['enrollment'];
    const now = {
      inventory: { hostname: '', os_version: '', resolve: null },
      packages: packages({ resolve_required: '21.1', resolve_mismatch: true }),
    };
    const settings = { state: 'never_started' as const };
    const space = { available: 1, total: 100, opened: {} };
    expect(ids({ status: status(now), settings, space })).not.toEqual([]);
    expect(ids({ status: status({ ...now, enrollment: camera }), settings, space })).toEqual([]);
  });

  it('leave a depot alone with Resolve', () => {
    const depot = status(
      { inventory: { hostname: '', os_version: '', resolve: null }, volume: { state: 'missing' } },
      'depot',
    );
    expect(ids({ status: depot, settings: { state: 'never_started' } })).toEqual([]);
  });

  it('tell a render machine that it does nothing for the others yet', () => {
    expect(ids({ status: status({}, 'render'), mayRender: false })).toEqual(['consent']);
    expect(ids({ status: status({}, 'render'), mayRender: null })).toEqual([]);
    expect(ids({ mayRender: false })).toEqual([]);
  });

  it('name the older Resolve when two versions are in the library', () => {
    const one = {
      machine_id: 2,
      user: 'Léa',
      machine: 'MAC',
      version: '21.0.4',
      newer_machine: 'PC',
      newer_version: '21.1',
    };
    const [there] = notices(situation({ older: [one] }));
    expect(there?.level).toBe('warn');
    expect(there?.text).toEqual({
      key: 'window.older_resolve',
      values: { machine: 'MAC', version: '21.0.4', other: 'PC', newer: '21.1' },
    });
    const [here] = notices(situation({ older: [{ ...one, machine_id: 1 }] }));
    expect(here?.text.key).toBe('window.older_resolve_here');
  });

  it('ask to open the window again after an update', () => {
    expect(ids({ appVersion: '0.15.0' })).toEqual(['reopen']);
    expect(ids({ toSign: true })).toEqual(['sign']);
  });
});

describe('the place of a notice', () => {
  it('hides it where the whole story is told', () => {
    expect(isPlace('station', 'station')).toBe(true);
    expect(isPlace({ project: 7 }, { project: 7 })).toBe(true);
    expect(isPlace({ project: 7 }, { project: 8 })).toBe(false);
    expect(isPlace(null, 'station')).toBe(false);
    expect(isPlace('station', null)).toBe(false);
  });
});
