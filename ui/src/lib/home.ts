// The first page: the answer to "can something be lost today?" as one
// sentence, then what is left to do. The answer is the one of `verdict`: this
// only finds the words, and claims nothing more.
import type { Message } from './agent';
import type {
  AdminProject,
  BackupStatus,
  CopyCounts,
  InviteRow,
  Machine,
  MachinePackages,
  MachineSafety,
  Safety,
} from './api';
import { failureText } from './failure';
import type { MessageKey } from './i18n';
import { activeMachines, isBehind, type Attention, type Verdict } from './overview';
import type { Route } from './routes';
import { whenText } from './when';

export interface Link {
  route: Route;
  text: Message;
}

export interface Headline {
  answer: 'loading' | Verdict['answer'];
  title: Message;
  help: Message[];
  action: Link | null;
  /** What is told below: the title already says the first one. */
  rest: Attention[];
}

/** The worst first: what is lost, what a single failure would lose, then what
 * nobody can promise. */
const ORDER: Attention['kind'][] = [
  'missing',
  'damaged',
  'rush_alone',
  'alone',
  'no_admin_key',
  'backup_none',
  'backup_library',
  'backup_late',
  'backup_never',
  'depot_silent',
  'unsure',
  'safety_unknown',
];

const FILES: Route = { page: 'files' };
const files = (n: number): Link => ({
  route: FILES,
  text: { key: 'home.see_files', values: { n } },
});
const link = (page: 'backups' | 'invite_nas' | 'team', key: MessageKey): Link => ({
  route: { page },
  text: { key },
});

/** The one machine that holds every file which is in a single place. */
function holder(safety: Safety | null | undefined, machines: Machine[]): Machine | null {
  const alone = safety?.total.alone ?? 0;
  const found = safety?.machines.find((one) => one.alone === alone && alone > 0);
  return machines.find((machine) => machine.id === found?.id) ?? null;
}

/** What to do for files that a single machine has. */
function shelter(
  machines: Machine[],
  on: Machine | null,
  count: number,
  safety: Safety | null | undefined,
): Message[] {
  const nas = activeMachines(machines).filter((machine) => machine.role === 'depot');
  if (nas.length === 0) {
    return [{ key: 'home.alone_no_nas' }];
  }
  if (on === null) {
    return [{ key: 'home.alone_several', values: { n: count } }];
  }
  if (on.role === 'depot') {
    const state = safety?.machines.find((one) => one.id === on.id);
    if (state?.silent || state?.storage?.missing) {
      // Nobody can fetch them from there.
      return [{ key: 'home.alone_nas_away', values: { machine: on.name, n: count } }];
    }
    return [{ key: 'home.alone_at_nas', values: { n: count } }];
  }
  return [
    {
      key: on.online ? 'home.alone_online' : 'home.alone_offline',
      values: { machine: on.name, n: count },
    },
  ];
}

export function headline(
  verdict: Verdict,
  safety: Safety | null | undefined,
  machines: Machine[],
): Headline {
  const why = [...verdict.why].sort((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind));
  const [worst, ...rest] = why;
  if (worst === undefined) {
    if (safety === undefined || safety === null) {
      return {
        answer: 'loading',
        title: { key: 'home.loading' },
        help: [],
        action: null,
        rest: [],
      };
    }
    const nothing = safety.total.files === 0;
    const left = safety.total.offloaded > 0;
    return {
      answer: 'no',
      title: { key: nothing ? 'home.no_files' : left ? 'home.as_chosen' : 'home.all_safe' },
      help: [
        { key: nothing ? 'home.no_files_help' : left ? 'home.as_chosen_help' : 'home.safe_help' },
      ],
      action: null,
      rest: [],
    };
  }
  const say = (
    title: MessageKey,
    values: Message['values'],
    help: Message[],
    action: Link | null = null,
  ): Headline => ({
    answer: verdict.answer,
    title: values ? { key: title, values } : { key: title },
    help,
    action,
    rest,
  });
  switch (worst.kind) {
    case 'missing':
      return say(
        'home.missing',
        { n: worst.count },
        [{ key: 'home.missing_help', values: { n: worst.count } }],
        files(worst.count),
      );
    case 'damaged':
      return say(
        'home.damaged',
        { n: worst.count },
        [{ key: 'home.damaged_help' }],
        link('backups', 'home.see_damaged'),
      );
    case 'rush_alone':
    case 'alone': {
      const on = holder(safety, machines);
      const { count: n } = worst;
      const help = shelter(machines, on, n, safety);
      if (rest.length === 0) {
        help.push({ key: 'home.rest_safe' });
      }
      return say(`home.${worst.kind}`, { n }, help, files(safety?.total.alone ?? n));
    }
    case 'no_admin_key':
      return say('home.not_backed_up', undefined, [{ key: 'home.no_key_help' }]);
    case 'backup_none':
      return say(
        'home.not_backed_up',
        undefined,
        [{ key: 'home.no_nas_help' }],
        link('invite_nas', 'home.invite_nas'),
      );
    case 'backup_never':
    case 'backup_late':
    case 'backup_library':
      return say(
        `home.${worst.kind}`,
        undefined,
        [{ key: `home.${worst.kind}_help` }],
        link('backups', 'home.see_backups'),
      );
    case 'depot_silent':
      return say(
        'home.unsure',
        undefined,
        [{ key: 'home.nas_silent_help', values: { machine: worst.machine } }],
        link('team', 'home.see_team'),
      );
    case 'unsure':
      return say(
        'home.unsure',
        undefined,
        [{ key: 'home.unsure_help', values: { n: worst.count } }],
        files(worst.count),
      );
    default:
      return say('home.unknown', undefined, [{ key: 'home.unknown_help' }]);
  }
}

/** The rushes that the workstations left to the NAS on purpose. Nothing to do, but always
 * told: a failure of the NAS would lose them. `null`: none. */
export function chosen(safety: Safety | null | undefined): Link | null {
  const n = safety?.total.offloaded ?? 0;
  return n > 0 ? { route: FILES, text: { key: 'home.offloaded', values: { n } } } : null;
}

/** One thing to do, and where. */
export function toDo(
  item: Attention,
  machines: Machine[],
): { text: Message; route: Route | null; why: Message | null } {
  const values: Record<string, string | number> = {};
  for (const [name, value] of Object.entries(item)) {
    if (typeof value === 'string' || typeof value === 'number') {
      values[name === 'count' ? 'n' : name] = value;
    }
  }
  return {
    text: { key: `attention.${item.kind}`, values },
    route: whereToAct(item, machines),
    why: item.kind === 'failed' ? failureText(item.error) : null,
  };
}

function whereToAct(item: Attention, machines: Machine[]): Route | null {
  if ('machine' in item) {
    // Two machines can have the same name: the list then, not one at random.
    const found = activeMachines(machines).filter((machine) => machine.name === item.machine);
    return found.length === 1 ? { page: 'machine', id: found[0]!.id } : { page: 'team' };
  }
  switch (item.kind) {
    case 'missing':
    case 'rush_alone':
    case 'alone':
    case 'unsure':
      return FILES;
    case 'backup_none':
      return { page: 'invite_nas' };
    case 'damaged':
    case 'backup_never':
    case 'backup_late':
    case 'backup_library':
      return { page: 'backups' };
    case 'unpublished':
      return { page: 'software' };
    default:
      // In the application, or on this page.
      return null;
  }
}

export type Tone = 'ok' | 'warn' | 'bad' | 'muted' | '';

export interface Standing {
  text: Message;
  tone: Tone;
}

/** When a machine was last heard. The server does not know whether it is off. */
export function presenceOf(machine: Machine, now: number): Standing {
  if (machine.online) {
    return { text: { key: 'machine.online' }, tone: '' };
  }
  return machine.last_seen_at === null
    ? { text: { key: 'machine.never_seen' }, tone: 'muted' }
    : {
        text: { key: 'machine.offline', values: { when: whenText(machine.last_seen_at, now) } },
        tone: 'muted',
      };
}

/** What a machine needs, the worst first. */
export function troubles(
  machine: Machine,
  line: MachinePackages | undefined,
  state: MachineSafety | undefined,
  published: number | null,
): Standing[] {
  const found: Standing[] = [];
  const say = (tone: Tone, key: MessageKey, values?: Message['values']) =>
    found.push({ tone, text: values ? { key, values } : { key } });
  const report = line?.report;
  const count = (wanted: string) =>
    (report?.packages ?? []).filter((item) => item.state === wanted).length;
  if (report?.refused) {
    say('bad', 'machine.refused');
  }
  if (report?.resolve_mismatch) {
    say('bad', 'machine.resolve_mismatch', { version: report.resolve_required ?? '' });
  }
  if (machine.older_resolve) {
    say('warn', 'machine.older_resolve', {
      version: machine.older_resolve.version,
      other: machine.older_resolve.newer_machine,
      newer: machine.older_resolve.newer_version,
    });
  }
  if (isBehind(machine)) {
    say('warn', 'machine.old_folders');
  }
  if (count('failed') > 0) {
    say('bad', 'machine.failed', { n: count('failed') });
  }
  if (state?.storage?.missing) {
    say('warn', 'machine.disk_missing');
  } else if (state?.low) {
    say(machine.role === 'depot' ? 'bad' : 'warn', 'machine.space_low');
  }
  if (count('manual') > 0) {
    say('warn', 'machine.manual', { n: count('manual') });
  }
  const behind =
    published !== null && report !== undefined && (report.manifest_version ?? 0) < published;
  if (behind && found.length === 0) {
    say('warn', 'machine.behind');
  }
  return found;
}

/** The copies of a project, in a few words. Never more than what was counted:
 * a file other than a rush is safe on the NAS alone, so never "twice". */
export function copiesOf(counts: CopyCounts | undefined): Standing | null {
  if (!counts) {
    return null;
  }
  const lost = counts.missing + counts.damaged;
  if (lost > 0) {
    return { tone: 'bad', text: { key: 'copies.lost', values: { n: lost } } };
  }
  if (counts.alone > 0) {
    return { tone: 'warn', text: { key: 'copies.alone', values: { n: counts.alone } } };
  }
  if (counts.unsure > 0) {
    return { tone: 'warn', text: { key: 'copies.unsure', values: { n: counts.unsure } } };
  }
  if (counts.files === 0) {
    return { tone: 'muted', text: { key: 'copies.empty' } };
  }
  if (counts.offloaded > 0) {
    return { tone: 'muted', text: { key: 'copies.offloaded', values: { n: counts.offloaded } } };
  }
  return { tone: 'ok', text: { key: 'copies.safe' } };
}

export interface Step {
  name: 'key' | 'nas' | 'person';
  state: 'done' | 'now' | 'later';
}

/** The first visits, until the team has what it needs to work. `null`: it
 * works, or there is something to protect already. */
export function firstSteps(
  hasKey: boolean,
  machines: Machine[],
  projects: Pick<AdminProject, 'id'>[],
  safety: Safety | null | undefined,
): Step[] | null {
  if (projects.length > 0 || (safety?.total.files ?? 0) > 0) {
    return null;
  }
  const active = activeMachines(machines);
  const done: [Step['name'], boolean][] = [
    ['key', hasKey],
    ['nas', active.some((machine) => machine.role === 'depot')],
    ['person', active.some((machine) => machine.role !== 'depot')],
  ];
  if (done.every(([, isDone]) => isDone)) {
    return null;
  }
  const now = done.find(([, isDone]) => !isDone)?.[0];
  return done.map(([name, isDone]) => ({
    name,
    state: isDone ? 'done' : name === now ? 'now' : 'later',
  }));
}

/** Whether an invitation for this step is already on its way. */
export function isInvited(step: Step['name'], invites: InviteRow[]): boolean {
  return invites.some(
    (invite) =>
      invite.status === 'pending' &&
      (step === 'nas') === (invite.machine_role === 'depot') &&
      step !== 'key',
  );
}

/** The last backup that the NAS wrote and read again. */
export function backupLine(backups: BackupStatus | null, now: number): Message | null {
  const good = backups?.last_good;
  return good ? { key: 'home.backup', values: { when: whenText(good.made_at, now) } } : null;
}
