import { describe, expect, it } from 'vitest';

import type { AgentStatus, Disk, DiskList } from './agent';
import { isSettled, onlyDisk, todo, type Setup } from './todo';

const disk = (id: string): Disk => ({ id, name: id, free: 1, total: 2, internal: true });
const disks = (volume: DiskList['volume'], ...ids: string[]): DiskList => ({
  volume,
  disks: ids.map(disk),
  preferred: ids[0] ?? null,
});

/** A workstation where all is done, changed as each test needs. */
function setup(more: Partial<Setup> = {}, status: Partial<AgentStatus> = {}): Setup {
  return {
    status: {
      version: '1.0.0',
      enrollment: { machine_role: 'workstation', connection: 'connected' },
      inventory: { hostname: 'x', os_version: 'x', resolve: { edition: null, version: '20.2' } },
      packages: { resolve_required: '20.2', resolve_mismatch: false, packages: [] },
      tunnel: 'open',
      volume: { state: 'ready' },
      ...status,
    } as unknown as AgentStatus,
    disks: null,
    settings: { state: 'ready' },
    library: { prepared: false, state: 'joined' },
    silent: false,
    fresh: true,
    ...more,
  };
}
const packages = (more: object) =>
  ({ resolve_required: '20.2', packages: [], ...more }) as unknown as AgentStatus['packages'];

describe('what is left to do', () => {
  it('is nothing on a workstation that is ready', () => {
    expect(todo(setup())).toEqual([]);
    expect(isSettled(setup())).toBe(true);
  });

  it('asks for the disk only when there is a choice', () => {
    const absent = { volume: { state: 'absent' as const } };
    expect(todo(setup({ disks: disks('absent', 'a', 'b') }, absent))).toEqual(['disk']);
    expect(todo(setup({ disks: disks('absent', 'a') }, absent))).toEqual([]);
    expect(isSettled(setup({ disks: disks('absent', 'a') }, absent))).toBe(false);
    // The list is older than the volume.
    expect(todo(setup({ disks: disks('absent', 'a', 'b') }))).toEqual([]);
    expect(onlyDisk(disks('absent', 'a'))).toBe('a');
    expect(onlyDisk(disks('absent', 'a', 'b'))).toBeNull();
    expect(onlyDisk(disks('missing', 'a'))).toBeNull();
    expect(onlyDisk(disks('absent'))).toBeNull();
  });

  it('asks for Resolve, except while Banc is at it', () => {
    const wrong = (phase: string) =>
      setup({}, { packages: packages({ resolve_mismatch: true, resolve_installer: { phase } }) });
    expect(todo(wrong('ready'))).toEqual(['resolve']);
    expect(todo(wrong('no_installer'))).toEqual(['resolve']);
    expect(todo(wrong('failed'))).toEqual(['resolve']);
    expect(todo(wrong('restart_needed'))).toEqual(['resolve']);
    for (const phase of ['downloading', 'waiting_for_resolve', 'installing']) {
      expect(todo(wrong(phase))).toEqual([]);
      expect(isSettled(wrong(phase))).toBe(false);
    }
  });

  it('asks for what is installed by hand and for the settings', () => {
    const manual = packages({ packages: [{ id: 'x', state: 'manual' }] });
    expect(todo(setup({}, { packages: manual }))).toEqual(['packages']);
    expect(todo(setup({ settings: { state: 'never_started' } }))).toEqual(['settings']);
    expect(todo(setup({ settings: { state: 'volume_missing' } }))).toEqual([]);
  });

  it('asks to open Resolve for the library, once the rest is done', () => {
    const waits = { tunnel: 'waiting_for_resolve' as const };
    const closed = { prepared: false, state: 'resolve_closed' as const };
    expect(todo(setup({ library: closed }, waits))).toEqual(['library']);
    expect(todo(setup({ library: null }, waits))).toEqual(['library']);
    // Nothing to say of a closed Resolve on an ordinary day.
    expect(todo(setup({ library: closed, fresh: false }, waits))).toEqual([]);
    const settings = { state: 'never_started' as const };
    expect(todo(setup({ library: closed, settings }, waits))).toEqual(['settings']);
    expect(isSettled(setup({ library: closed }, waits))).toBe(false);
    expect(isSettled(setup({ library: null }, { tunnel: 'off' }))).toBe(true);
  });

  it('shows the library that waits for a person, not one out of reach', () => {
    const library = (state: string) =>
      setup({ library: { prepared: false, state, reason: 'x' } as unknown as Setup['library'] });
    expect(todo(library('not_declared'))).toEqual(['library']);
    expect(todo(library('project_open'))).toEqual(['library']);
    expect(todo(library('blocked'))).toEqual([]);
    expect(todo(library('volume_needed'))).toEqual([]);
  });

  it('asks a camera assistant for nothing of Resolve', () => {
    const enrollment = {
      machine_role: 'workstation',
      person_role: 'editor',
      person_role_exact: 'camera',
      connection: 'connected',
    } as AgentStatus['enrollment'];
    const without = {
      enrollment,
      inventory: { hostname: 'x', os_version: 'x', resolve: null },
      tunnel: 'waiting_for_resolve' as const,
    };
    const now = { settings: { state: 'never_started' as const }, library: null };
    expect(todo(setup(now, without))).toEqual([]);
    expect(isSettled(setup(now, without))).toBe(true);
    const absent = { ...without, volume: { state: 'absent' as const } };
    expect(todo(setup({ ...now, disks: disks('absent', 'a', 'b') }, absent))).toEqual(['disk']);
  });

  it('leaves the depot alone', () => {
    const enrollment = { machine_role: 'depot', connection: 'connected' };
    const depot = { enrollment, volume: undefined, packages: null } as unknown as AgentStatus;
    expect(todo(setup({ settings: null, library: null }, depot))).toEqual([]);
    expect(isSettled(setup({ settings: null, library: null }, depot))).toBe(true);
  });
});
