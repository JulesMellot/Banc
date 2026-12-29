import type { Machine } from './api';

/**
 * What to ask before a machine is revoked. A depot that joins again has
 * another identity, and never uses the files of the one before.
 */
export function revokeQuestion(machine: Pick<Machine, 'role'>) {
  return machine.role === 'depot' ? 'machines.revoke_confirm_depot' : 'machines.revoke_confirm';
}
