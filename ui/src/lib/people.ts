import { locale } from './i18n/current.svelte';
// The team as its admin sees it: people and their workstations, the invitations
// on their way, then the machines that everybody shares.
import type { InviteRow, Machine, MachineRole } from './api';
import { activeMachines } from './overview';

export type Row =
  | { of: 'machine'; key: string; name: string; again: boolean; machine: Machine }
  | { of: 'invite'; key: string; name: string; again: boolean; invite: InviteRow };

export interface Team {
  people: Row[];
  shared: Row[];
}

export function teamOf(machines: Machine[], invites: InviteRow[]): Team {
  const rows: (Row & { role: MachineRole })[] = [
    ...activeMachines(machines).map((machine) => ({
      of: 'machine' as const,
      key: `m${machine.id}`,
      name: machine.user_name,
      again: false,
      role: machine.role,
      machine,
    })),
    ...invites
      .filter((invite) => invite.status === 'pending')
      .map((invite) => ({
        of: 'invite' as const,
        key: `i${invite.id}`,
        name: invite.user_name,
        again: false,
        role: invite.machine_role,
        invite,
      })),
  ];
  // The sort is stable: the machines of a person come before their invitations.
  const byName = new Intl.Collator(locale(), { sensitivity: 'base', numeric: true });
  rows.sort((a, b) => byName.compare(a.name, b.name));
  const people = rows.filter((row) => row.role === 'workstation');
  people.forEach((row, index) => {
    // The name once, above the others.
    row.again = people[index - 1]?.name === row.name;
  });
  const order: MachineRole[] = ['depot', 'render'];
  const shared = rows
    .filter((row) => row.role !== 'workstation')
    .sort((a, b) => order.indexOf(a.role) - order.indexOf(b.role));
  return { people, shared };
}

/** What is over: kept to know who had what. */
export function pastOf(machines: Machine[], invites: InviteRow[]) {
  return {
    machines: machines.filter((machine) => machine.revoked_at !== null),
    invites: invites.filter((invite) => invite.status !== 'pending'),
  };
}
