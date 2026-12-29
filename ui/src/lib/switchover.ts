import { locale } from './i18n/current.svelte';
// The change of the team's version of Resolve, in words.
import type { AgentStatus, Message } from './agent';
import type { SwitchoverChange, SwitchoverFailure, SwitchoverMachine } from './api';
import type { MessageKey } from './i18n';
import { whenText } from './when';

const DATES = () => new Intl.DateTimeFormat(locale(), { dateStyle: 'long', timeStyle: 'short' });

export const dateText = (seconds: number) => DATES().format(new Date(seconds * 1000));

/** Unix seconds as `<input type="datetime-local">` holds them, in local time. */
export function toInput(seconds: number): string {
  const local = new Date(seconds * 1000);
  local.setMinutes(local.getMinutes() - local.getTimezoneOffset());
  return local.toISOString().slice(0, 16);
}

/** `null` without a whole date. */
export function fromInput(text: string): number | null {
  const time = new Date(text).getTime();
  return text === '' || Number.isNaN(time) ? null : Math.floor(time / 1000);
}

/** Whether a version is the one required: "21.1" accepts "21.1.2"
 * (`RequiredResolve::accepts`). */
export function accepts(required: string, version: string): boolean {
  return version === required || version.startsWith(`${required}.`);
}

/** What the window tells the person of a workstation. */
export function stationNotice(status: AgentStatus, now = Date.now() / 1000): Message[] {
  const report = status.packages ?? null;
  const change = report?.switchover ?? null;
  if (change === null) {
    return [];
  }
  const { version } = change;
  const inResolve = status.tunnel === 'open';
  const lines: Message[] = [];
  const say = (name: string, values: Message['values'] = { version }) =>
    lines.push({ key: `switchover.station.${name}` as MessageKey, values });
  switch (change.step) {
    case 'planned':
      say('planned', { version, when: whenText(change.starts_at, now) });
      say(change.ready ? 'ready' : 'not_ready');
      break;
    case 'closing':
      say(inResolve ? 'closing' : 'closing_out');
      break;
    case 'backing_up':
      say('backing_up');
      break;
    case 'open':
    case 'upgrading':
    case 'done':
      if (report?.resolve_mismatch) {
        say('install');
      } else if (change.waits_for) {
        say('turn', { machine: change.waits_for });
      } else if (change.step !== 'done') {
        say(change.step === 'upgrading' && inResolve ? 'yours' : 'first');
      }
      break;
    default:
  }
  if (change.clock_off) {
    say('clock');
  }
  return lines;
}

/** Why there is no backup, for the admin: what it means, then the cause. */
export function trouble(change: SwitchoverChange): MessageKey[] {
  const because = (key: MessageKey, failure: SwitchoverFailure | null): MessageKey[] =>
    failure === null ? [] : [key, `switchover.reason.${failure}`];
  switch (change.step) {
    case 'planned':
      return change.failure === null
        ? because('switchover.cannot_start', change.missing)
        : because('switchover.given_up', change.failure);
    case 'backing_up':
      return because('switchover.trying', change.failure);
    default:
      return [];
  }
}

export type MachineState =
  'in_library' | 'updated' | 'too_early' | 'ready' | 'not_ready' | 'blocked';

/** What the admin reads of each workstation. */
export function machineState(change: SwitchoverChange, machine: SwitchoverMachine): MachineState {
  const open = ['open', 'upgrading', 'done'].includes(change.step);
  if (!open && machine.in_library) {
    return 'in_library';
  }
  if (machine.updated) {
    return open ? 'updated' : 'too_early';
  }
  if (open) {
    return 'blocked';
  }
  return machine.ready ? 'ready' : 'not_ready';
}

/** Whether a change is still to come or going on. */
export function isLive(change: SwitchoverChange): boolean {
  return change.step !== 'done' && change.step !== 'cancelled';
}
