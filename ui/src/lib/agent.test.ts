import { describe, expect, it } from 'vitest';

import {
  CommandError,
  commands,
  inWindow,
  isOlder,
  libraryMayChange,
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
  const at = (state: 'joined' | 'resolve_closed' | 'not_declared' | 'not_selected') => ({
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

  it('stops looking once joined, or while Resolve is closed', () => {
    expect(libraryMayChange(at('joined'))).toBe(false);
    expect(libraryMayChange(at('resolve_closed'))).toBe(false);
    expect(libraryMayChange(at('not_declared'))).toBe(true);
    expect(libraryMayChange(unverified('python_missing'))).toBe(true);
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
