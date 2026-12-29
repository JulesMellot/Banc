import { describe, expect, it } from 'vitest';

import type { OriginalLinks, RushesState } from './agent';
import { t } from './i18n';
import { onProxies } from './on-proxies';

function known(links: Partial<OriginalLinks>, linking = false): RushesState {
  return {
    state: 'known',
    running: false,
    stopping: false,
    importing: false,
    linking,
    paused: false,
    import: {
      at: 1,
      total: 0,
      done: 0,
      imported: 0,
      already: 0,
      refused: { count: 0, names: [] },
      unread: { count: 0, names: [] },
      elsewhere: [],
      links: {
        total: 0,
        tried: 0,
        linked: 0,
        waiting: 0,
        kept: {},
        graded: { count: 0, names: [] },
        stopped: false,
        ...links,
      },
      end: null,
    },
    run: null,
    leftover: false,
    lost: false,
  };
}

describe('the clips on their proxies', () => {
  it('are counted in one line, and nothing is asked', () => {
    const quiet = onProxies(12, known({ waiting: 12 }));
    expect(quiet.line).toEqual({ key: 'rushes.on_proxies', values: { n: 12 } });
    expect(quiet).toMatchObject({ groups: [], stopped: false, ask: false });
    // An older server or an older session helper says nothing.
    for (const count of [0, undefined]) {
      expect(onProxies(count, null).line).toBeNull();
    }
    const older = known({});
    delete older.import?.links;
    expect(onProxies(1, older).groups).toEqual([]);
  });

  it('wait for a person only in doubt, or after a change that went wrong', () => {
    const one = { count: 1, names: ['Rushes/A001.braw'] };
    const doubt = onProxies(1, known({ kept: { doubt: one } }));
    expect(doubt.ask).toBe(true);
    expect(doubt.groups).toEqual([{ key: 'rushes.kept.doubt', n: 1, names: one.names }]);
    // A click changes nothing to another take.
    expect(onProxies(1, known({ kept: { different: one } })).ask).toBe(false);
    expect(onProxies(1, known({ kept: { later: one } })).groups[0]?.key).toBe('rushes.kept');
    expect(onProxies(1, known({ stopped: true }))).toMatchObject({ stopped: true, ask: true });
    expect(onProxies(0, known({ graded: one })).groups[0]?.key).toBe('rushes.graded');
    // Not while it changes under the eyes.
    expect(onProxies(1, known({ stopped: true }, true)).ask).toBe(false);
  });

  it('agree with their number', () => {
    expect(t('rushes.on_proxies', { n: 1 })).toMatch(/^1 plan est encore sur son proxy/);
    expect(t('rushes.on_proxies', { n: 2 })).toMatch(/^2 plans sont encore sur leurs proxys/);
  });
});
