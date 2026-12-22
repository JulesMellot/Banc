import { describe, expect, it } from 'vitest';

import {
  CommandError,
  commands,
  inWindow,
  isOlder,
  libraryMayChange,
  libraryOffered,
  needsPerson,
  nextLibraryStep,
  RESTART_MS,
  silence,
  UPDATE_MS,
} from './agent';

describe('commands', () => {
  it('passes the arguments with the names the Rust side expects', async () => {
    const calls: [string, unknown][] = [];
    const client = commands(async <T>(command: string, args?: Record<string, unknown>) => {
      calls.push([command, args]);
      return undefined as T;
    });
    await client.enrollWithKey('https://banc.example.com', 'abc-def', 'Station 3');
    await client.adminKeyConfirm('7K3QD');
    expect(calls).toEqual([
      [
        'enroll',
        { link: null, server: 'https://banc.example.com', key: 'abc-def', name: 'Station 3' },
      ],
      ['admin_key_confirm', { lastGroup: '7K3QD' }],
    ]);
  });

  it('copies a card and asks where it stands', async () => {
    const calls: unknown[] = [];
    const client = commands(<T>(command: string, args?: Record<string, unknown>) => {
      calls.push([command, args]);
      return Promise.resolve([] as T);
    });
    await client.copyCard('Film', { source: '/card', day: 3, camera: 'A' });
    await client.checkCards('Film');
    expect(calls).toEqual([
      ['ingest_copy', { project: 'Film', source: '/card', day: 3, camera: 'A' }],
      ['ingest_check', { project: 'Film' }],
    ]);
  });

  it('synchronizes a project by name', async () => {
    const calls: [string, unknown][] = [];
    const client = commands(async <T>(command: string, args?: Record<string, unknown>) => {
      calls.push([command, args]);
      return undefined as T;
    });
    await client.syncProject('Film', true);
    await client.projectStates(['Film']);
    expect(calls).toEqual([
      ['project_sync', { name: 'Film', originals: true }],
      ['project_states', { names: ['Film'] }],
    ]);
  });

  it('turns a refusal into a CommandError with its code', async () => {
    const client = commands(async () => {
      throw { code: 'agent_unreachable', message: 'no socket' };
    });
    const error = await client.status().catch((e: unknown) => e);
    expect(error).toBeInstanceOf(CommandError);
    expect((error as CommandError).code).toBe('agent_unreachable');
  });

  it('keeps a failure without a code readable', async () => {
    const client = commands(async () => {
      throw 'boom';
    });
    const error = (await client.status().catch((e: unknown) => e)) as CommandError;
    expect(error.code).toBe('unknown');
    expect(error.message).toBe('boom');
  });
});

describe('inWindow', () => {
  it('detects the Tauri window', () => {
    expect(inWindow({ __TAURI_INTERNALS__: {} })).toBe(true);
    expect(inWindow({})).toBe(false);
  });
});

describe('silence', () => {
  it('offers the installation only when the service is not registered', () => {
    expect(silence(false, undefined, 0)).toBe('missing');
    expect(silence(true, undefined, 0)).toBe('waiting');
    expect(silence(true, 'up_to_date', RESTART_MS)).toBe('stopped');
  });

  it('is patient during an update, not forever', () => {
    expect(silence(true, 'installing', RESTART_MS)).toBe('updating');
    expect(silence(true, 'downloading', RESTART_MS)).toBe('updating');
    expect(silence(true, 'installing', UPDATE_MS)).toBe('stopped');
  });
});

describe('needsPerson', () => {
  it('stays quiet unless the user has something to do', () => {
    for (const state of ['ready', 'volume_missing', 'resolve_missing', 'confirmed'] as const) {
      expect(needsPerson({ state })).toBe(false);
    }
    expect(needsPerson(null)).toBe(false);
    expect(needsPerson({ state: 'resolve_open' })).toBe(true);
    expect(needsPerson({ state: 'never_started' })).toBe(true);
    expect(
      needsPerson({
        state: 'manual',
        reason: 'unsupported',
        root: '/Volumes/Banc',
        mapped: 'B:\\',
      }),
    ).toBe(true);
  });
});

describe('the shared library', () => {
  const at = (state: 'off' | 'joined' | 'resolve_closed' | 'not_declared' | 'not_selected') => ({
    state,
    prepared: false,
  });
  const unverified = (reason: string) => ({
    state: 'unverified' as const,
    reason,
    prepared: false,
  });

  it('does not ask Resolve twice for a library it did not open', () => {
    expect(nextLibraryStep(null)).toBe('when_idle');
    expect(nextLibraryStep(at('not_declared'))).toBe('when_idle');
    expect(nextLibraryStep(at('not_selected'))).toBe('look');
    expect(nextLibraryStep(unverified('timed_out'))).toBe('look');
    expect(nextLibraryStep(unverified('scripting_disabled'))).toBe('when_idle');
  });

  it('never looks again once joined', () => {
    expect(libraryMayChange(at('joined'), 'open')).toBe(false);
    expect(libraryMayChange(at('joined'), 'waiting_for_resolve')).toBe(false);
  });

  it('rests only while the tunnel waits for Resolve', () => {
    for (const state of ['resolve_closed', 'off'] as const) {
      expect(libraryMayChange(at(state), 'waiting_for_resolve')).toBe(false);
      // The tunnel opened during the look, Resolve was closed and opened
      // again without the tunnel noticing, or the agent did not answer.
      expect(libraryMayChange(at(state), 'open')).toBe(true);
      expect(libraryMayChange(at(state), 'port_taken')).toBe(true);
      expect(libraryMayChange(at(state), 'database_unreachable')).toBe(true);
    }
  });

  it('keeps looking while something waits for the person', () => {
    expect(libraryMayChange(at('not_declared'), 'open')).toBe(true);
    expect(libraryMayChange(unverified('python_missing'), 'open')).toBe(true);
    expect(libraryMayChange(null, 'waiting_for_resolve')).toBe(true);
  });

  it('forgets everything when the library went away during a look', () => {
    for (const tunnel of ['off', 'unknown'] as const) {
      expect(libraryOffered(tunnel)).toBe(false);
      expect(libraryMayChange(null, tunnel)).toBe(false);
      expect(libraryMayChange(at('not_declared'), tunnel)).toBe(false);
    }
    expect(libraryOffered('waiting_for_resolve')).toBe(true);
  });
});

describe('versions', () => {
  it('compares number by number', () => {
    expect(isOlder('0.1.0', '0.4.0')).toBe(true);
    expect(isOlder('0.9.0', '0.10.0')).toBe(true);
    expect(isOlder('0.4.0', '0.4.0')).toBe(false);
    expect(isOlder('1.0.0', '0.9.9')).toBe(false);
  });
});
