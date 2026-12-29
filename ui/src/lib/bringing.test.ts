import { describe, expect, it } from 'vitest';

import type { RushesImport, RushesState } from './agent';
import { bringing } from './bringing';

const none: RushesImport['refused'] = { count: 0, names: [] };

function known(
  end: RushesImport['end'],
  change: Partial<RushesState> = {},
  refused = none,
): RushesState {
  return {
    state: 'known',
    running: false,
    stopping: false,
    importing: false,
    paused: false,
    import: {
      at: 1,
      total: 0,
      done: 0,
      imported: 3,
      already: 0,
      refused,
      unread: none,
      elsewhere: [],
      end,
    },
    run: null,
    leftover: false,
    lost: false,
    ...change,
  };
}

const waiting = (reason: string, detail: string[] = []) =>
  known({ how: 'waiting', reason, detail });

describe('the files that Banc puts in Resolve', () => {
  it('has no button and no word when all went well', () => {
    for (const state of [known({ how: 'done' }), known(null, { import: null })]) {
      expect(bringing(state, true)).toEqual({ line: null, level: 'muted', again: null });
    }
    expect(bringing(null, true)).toBeNull();
    expect(bringing(known(null, { importing: true }), true)).toBeNull();
    expect(bringing(known(null, { linking: true }), true)).toBeNull();
  });

  it('goes on only when the person who stopped it says so', () => {
    const state = bringing(known({ how: 'stopped' }, { paused: true }), false);
    expect(state?.line?.key).toBe('rushes.paused');
    expect(state?.again).toBe('rushes.go_on');
  });

  it('says quietly what ends by itself', () => {
    const held = bringing(waiting('bins_held', ['D03 / A2']), true);
    expect(held).toEqual({
      line: { key: 'rushes.waiting.bins_held', values: { detail: 'D03 / A2' } },
      level: 'muted',
      again: null,
    });
    expect(bringing(waiting('resolve_dialog'), true)?.line?.key).toBe('rushes.waiting');
    expect(bringing(waiting('resolve_needed'), false)?.line).toBeNull();
  });

  it('offers to try again after a failure', () => {
    const failed = bringing(waiting('error', ['project_disk']), true);
    expect(failed).toMatchObject({ line: { key: 'error.project_disk' }, level: 'warn' });
    expect(failed?.again).toBe('rushes.again');
    const refused = known({ how: 'done' }, {}, { count: 1, names: ['a.mov'] });
    expect(bringing(refused, true)).toEqual({ line: null, level: 'muted', again: 'rushes.again' });
  });
});
