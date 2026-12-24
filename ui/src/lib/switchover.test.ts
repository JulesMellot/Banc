import { describe, expect, it } from 'vitest';

import type { AgentStatus, TunnelState } from './agent';
import type { Standing, SwitchoverChange, SwitchoverMachine } from './api';
import fr from './i18n/fr.json';
import {
  accepts,
  fromInput,
  machineState,
  stationNotice,
  toInput,
  trouble,
  type MachineState,
} from './switchover';

const AT = 1_800_000_000;

const change = (over: Partial<SwitchoverChange>): SwitchoverChange => ({
  version: '22.0',
  from: '21.1',
  at: AT,
  starts_at: AT,
  step: 'planned',
  failure: null,
  missing: null,
  closed_at: null,
  dump: null,
  opened_at: null,
  upgrader: null,
  turn_lost: false,
  upgraded_at: null,
  can_be_undone: true,
  ...over,
});

describe('the change of version on a workstation', () => {
  const said = (standing: Partial<Standing>, tunnel: TunnelState, mismatch = false) => {
    const status: AgentStatus = {
      version: '0',
      enrollment: null,
      inventory: { hostname: '', os_version: '', resolve: null },
      tunnel,
      packages: {
        manifest_version: 2,
        refused: null,
        resolve_mismatch: mismatch,
        resolve_required: null,
        packages: [],
        switchover: { version: '22.0', starts_at: AT, step: 'planned', ...standing },
      },
    };
    return stationNotice(status).map((line) => {
      expect(fr).toHaveProperty([line.key]);
      return line.key.replace('switchover.station.', '');
    });
  };

  it('says at each step what to do here', () => {
    expect(said({}, 'open')).toEqual(['planned', 'not_ready']);
    expect(said({ ready: true }, 'open')).toEqual(['planned', 'ready']);
    expect(said({ ready: true, clock_off: true }, 'open')).toEqual(['planned', 'ready', 'clock']);
    expect(said({ step: 'closing' }, 'open')).toEqual(['closing']);
    expect(said({ step: 'closing' }, 'waiting_for_resolve')).toEqual(['closing_out']);
    expect(said({ step: 'backing_up' }, 'waiting_for_resolve')).toEqual(['backing_up']);
    expect(said({ step: 'open' }, 'waiting_for_resolve', true)).toEqual(['install']);
    expect(said({ step: 'open' }, 'waiting_for_resolve')).toEqual(['first']);
    expect(said({ step: 'upgrading' }, 'open')).toEqual(['yours']);
    // The one that had the turn went away.
    expect(said({ step: 'upgrading' }, 'waiting_for_resolve')).toEqual(['first']);
    expect(said({ step: 'upgrading', waits_for: 'Mac' }, 'held')).toEqual(['turn']);
    expect(said({ step: 'upgrading', waits_for: 'Mac' }, 'held', true)).toEqual(['install']);
    expect(said({ step: 'done' }, 'open')).toEqual([]);
    expect(said({ step: 'done' }, 'waiting_for_resolve', true)).toEqual(['install']);
    expect(said({ step: 'unknown' }, 'open')).toEqual([]);
  });

  it('says nothing without a change', () => {
    const inventory = { hostname: '', os_version: '', resolve: null };
    expect(stationNotice({ version: '0', enrollment: null, inventory })).toEqual([]);
  });
});

describe('the change of version for the admin', () => {
  it('says why there is no backup', () => {
    const reasons = [
      'no_admin_key',
      'no_depot',
      'depot_offline',
      'no_dump',
      'backup_failed',
      'refused',
      'timed_out',
    ] as const;
    for (const reason of reasons) {
      const missing = trouble(change({ missing: reason }));
      expect(missing).toEqual(['switchover.cannot_start', `switchover.reason.${reason}`]);
      const failed = trouble(change({ failure: reason, missing: 'no_depot' }));
      expect(failed).toEqual(['switchover.given_up', `switchover.reason.${reason}`]);
      const trying = trouble(change({ step: 'backing_up', failure: reason }));
      expect(trying).toEqual(['switchover.trying', `switchover.reason.${reason}`]);
      [...missing, ...failed, ...trying].forEach((key) => expect(fr).toHaveProperty([key]));
    }
    expect(trouble(change({}))).toEqual([]);
    expect(trouble(change({ step: 'done', missing: 'no_depot' }))).toEqual([]);
  });

  it('says where each workstation is', () => {
    const state = (
      step: SwitchoverChange['step'],
      machine: Partial<SwitchoverMachine>,
      expected: MachineState,
    ) => {
      const found = machineState(change({ step }), {
        id: 1,
        name: 'Mac',
        user: 'Paul',
        connected: true,
        resolve: '21.1',
        updated: false,
        ready: false,
        in_library: false,
        ...machine,
      });
      expect(found).toBe(expected);
      expect(fr).toHaveProperty([`switchover.machine_state.${found}`]);
    };
    state('planned', {}, 'not_ready');
    state('planned', { ready: true }, 'ready');
    state('planned', { updated: true, ready: true }, 'too_early');
    state('closing', { in_library: true, ready: true }, 'in_library');
    state('open', {}, 'blocked');
    state('open', { ready: true }, 'blocked');
    state('upgrading', { updated: true, in_library: true }, 'updated');
    state('done', { connected: false }, 'blocked');
  });

  it('reads and writes the date in local time', () => {
    expect(fromInput('2027-03-05T18:30')).toBe(new Date(2027, 2, 5, 18, 30).getTime() / 1000);
    expect(toInput(fromInput('2027-03-05T18:30') ?? 0)).toBe('2027-03-05T18:30');
    expect(toInput(fromInput('2027-07-05T18:30') ?? 0)).toBe('2027-07-05T18:30');
    expect(fromInput('')).toBeNull();
    expect(fromInput('2027')).not.toBeNull();
    expect(fromInput('soon')).toBeNull();
  });

  it('compares versions as the agent does', () => {
    expect(accepts('21.1', '21.1')).toBe(true);
    expect(accepts('21.1', '21.1.2')).toBe(true);
    expect(accepts('21.1', '21.10')).toBe(false);
    expect(accepts('21.1.2', '21.1')).toBe(false);
  });
});
