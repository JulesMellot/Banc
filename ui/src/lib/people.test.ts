import { describe, expect, it } from 'vitest';

import type { InviteRow, Machine, MachineRole } from './api';
import { pastOf, teamOf } from './people';

const machine = (
  id: number,
  user_name: string,
  role: MachineRole = 'workstation',
  revoked = false,
) => ({ id, user_name, role, revoked_at: revoked ? 1 : null }) as Machine;
const invite = (
  id: number,
  user_name: string,
  machine_role: MachineRole = 'workstation',
  status: InviteRow['status'] = 'pending',
) => ({ id, user_name, machine_role, status }) as InviteRow;

describe('the team', () => {
  it('puts the machines and the invitation of a person together, the name once', () => {
    const { people } = teamOf(
      [machine(1, 'Paul'), machine(2, 'Inès'), machine(3, 'Paul')],
      [invite(1, 'Inès'), invite(2, 'Élodie')],
    );
    expect(people.map(({ key, again }) => [key, again])).toEqual([
      ['i2', false],
      ['m2', false],
      ['i1', true],
      ['m1', false],
      ['m3', true],
    ]);
  });

  it('keeps the shared machines apart, the NAS first', () => {
    const { people, shared } = teamOf(
      [machine(1, 'Atelier', 'render'), machine(2, 'Studio', 'depot')],
      [invite(1, 'NAS 2', 'depot')],
    );
    expect(people).toEqual([]);
    expect(shared.map(({ key }) => key)).toEqual(['i1', 'm2', 'm1']);
  });

  it('puts what is over somewhere else', () => {
    const machines = [machine(1, 'Paul', 'workstation', true), machine(2, 'Inès')];
    const invites = [invite(1, 'Paul', 'workstation', 'used'), invite(2, 'Sam')];
    const { people } = teamOf(machines, invites);
    expect(people.map(({ key }) => key)).toEqual(['m2', 'i2']);
    const past = pastOf(machines, invites);
    expect(past.machines.map(({ id }) => id)).toEqual([1]);
    expect(past.invites.map(({ id }) => id)).toEqual([1]);
  });
});
