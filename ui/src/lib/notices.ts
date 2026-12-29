// What needs a person, seen from every screen of the window: one short line
// each, the most serious first.
import {
  isCamera,
  isLow,
  isOlder,
  linkWarnings,
  resolveNotice,
  volumeWarning,
  type AgentStatus,
  type ConsolidationAnswer,
  type LibraryState,
  type Message,
  type OlderResolve,
  type ResolveSettings,
  type SyncState,
  type VolumeSpace,
} from './agent';
import type { Project } from './api';
import type { MessageKey } from './i18n';
import { fileSize } from './manifest';
import { stationNotice } from './switchover';

/** Where the whole story is told. The strip leaves it out there. */
export type Place = 'station' | 'renders' | 'sign' | { project: number };

export type Deed = 'install_update' | 'reopen' | 'install_resolve' | 'go';

export interface Notice {
  id: string;
  level: 'bad' | 'warn' | 'info';
  text: Message;
  place: Place | null;
  action: { label: MessageKey; deed: Deed } | null;
}

export interface Situation {
  status: AgentStatus;
  appVersion: string;
  settings: ResolveSettings | null;
  library: LibraryState | null;
  /** Resolve has been silent for too long to be only starting. */
  silent: boolean;
  /** A manifest waits for the admin's signature. */
  toSign: boolean;
  /** `false`: a render machine that nobody allowed to work for the others. */
  mayRender: boolean | null;
  projects: Project[];
  states: Record<string, SyncState>;
  /** The date of the last conflict a person has seen, by project. */
  seen: Record<number, number>;
  /** The files imported from elsewhere, by project. */
  imports: Record<number, ConsolidationAnswer>;
  space: VolumeSpace | null;
  /** Those in the library with an older Resolve than someone else there. */
  older: OlderResolve[];
}

const GO = { label: 'window.see', deed: 'go' } as const;

/** What the person has to do for the shared library, if anything. */
export function libraryNotice(library: LibraryState | null, silent: boolean): Message | null {
  switch (library?.state) {
    case 'blocked':
      return { key: 'window.library_blocked' };
    case 'unverified':
      // Resolve gives the same silence while it starts.
      return library.reason === 'scripting_disabled' && !silent ? null : { key: 'window.library' };
    case 'not_declared':
    case 'not_selected':
    case 'project_open':
    case 'project_not_saved':
    case 'volume_needed':
      return { key: 'window.library' };
    default:
      return null;
  }
}

/** The conflicts of a project that nobody has looked at. */
export function unseenConflicts(state: SyncState | undefined, seen: number | undefined): number {
  return (state?.conflicts ?? []).filter((conflict) => conflict.at > (seen ?? 0)).length;
}

export function notices(now: Situation): Notice[] {
  const { status, settings } = now;
  const found: Notice[] = [];
  const say = (
    id: string,
    level: Notice['level'],
    text: Message,
    place: Notice['place'] = 'station',
    action: Notice['action'] = place === null ? null : GO,
  ) => found.push({ id, level, text, place, action });

  const connection = status.enrollment?.connection;
  const works = status.enrollment?.machine_role !== 'depot';

  if (works) {
    const unplugged = volumeWarning(status.volume);
    if (unplugged) say('volume', 'bad', unplugged, null);
    for (const warning of linkWarnings(status)) {
      const lost = warning.key === 'team.library_lost';
      say(warning.key, lost ? 'bad' : 'info', warning, null);
    }
  }
  if (connection === 'connecting') {
    say('offline', 'warn', { key: 'window.offline' }, null);
  }

  // A camera assistant has no use of Resolve: nothing is said of it.
  if (works && !isCamera(status.enrollment)) {
    // Planned for later: told with Resolve, on the page of the workstation.
    const change = status.packages?.switchover;
    const [first] = change && change.step !== 'planned' ? stationNotice(status) : [];
    if (first) say('switchover', 'warn', first);

    const resolve = resolveNotice(status);
    const [line] = resolve?.lines ?? [];
    // The change of version already says it.
    if (resolve && line && first?.key !== 'switchover.station.install') {
      say(
        'resolve',
        'warn',
        line,
        'station',
        resolve.action === 'resolve_installer.install'
          ? { label: resolve.action, deed: 'install_resolve' }
          : GO,
      );
    }
    // Nothing to set without Resolve: the line above already says it.
    const has = (status.inventory.resolve ?? null) !== null;
    if (!has) {
      // Cards are copied all the same.
    } else if (settings?.state === 'manual' || settings?.state === 'never_started') {
      say('settings', 'warn', { key: `resolve_settings.short.${settings.state}` });
    } else if (settings?.state === 'resolve_open') {
      say('settings', 'info', { key: 'resolve_settings.short.resolve_open' });
    }
    const library = libraryNotice(now.library, now.silent);
    if (library) say('library', 'warn', library);
    for (const one of now.older) {
      const here = one.machine_id === status.enrollment?.machine_id;
      const { machine, version, newer_machine: other, newer_version: newer } = one;
      say(
        `older ${one.machine_id}`,
        'warn',
        {
          key: here ? 'window.older_resolve_here' : 'window.older_resolve',
          values: { machine, version, other, newer },
        },
        null,
      );
    }
  }

  const packages = status.packages;
  if (packages?.refused) {
    say('refused', 'bad', { key: 'workstation.packages_refused' });
  }
  const count = (state: string) =>
    (packages?.packages ?? []).filter((item) => item.state === state).length;
  if (count('failed') > 0) {
    say('packages_failed', 'warn', {
      key: 'window.package_failed',
      values: { n: count('failed') },
    });
  }
  if (count('manual') > 0) {
    say('packages_manual', 'warn', {
      key: 'window.package_manual',
      values: { n: count('manual') },
    });
  }

  for (const project of now.projects) {
    const values = { project: project.title ?? project.name };
    const there = { project: project.id };
    if (unseenConflicts(now.states[project.name], now.seen[project.id]) > 0) {
      say(`conflict ${project.id}`, 'warn', { key: 'window.conflict', values }, there);
    }
    const imports = now.imports[project.id];
    if (imports?.state === 'listed' && imports.stopped) {
      say(`stopped ${project.id}`, 'warn', { key: 'window.imports_stopped', values }, there);
    } else if (imports?.state === 'listed' && imports.files.some((one) => one.stage === 'ask')) {
      say(`ask ${project.id}`, 'warn', { key: 'window.imports_ask', values }, there);
    }
  }
  // It is counted in cards there, on the page of the shoot.
  if (now.space && isLow(now.space) && !isCamera(status.enrollment)) {
    const values = { free: fileSize(now.space.available) };
    say('space', 'warn', { key: 'window.low_space', values });
  }
  if (status.enrollment?.machine_role === 'render' && now.mayRender === false) {
    say('consent', 'warn', { key: 'queue.consent.render_machine' }, 'renders');
  }
  if (now.toSign) {
    say('sign', 'info', { key: 'window.sign' }, 'sign', {
      label: 'window.sign_action',
      deed: 'go',
    });
  }

  const { update } = status;
  const version = update?.version ?? '';
  if (update?.phase === 'available') {
    say('update', 'info', { key: 'update.available', values: { version } }, 'station', {
      label: 'update.install',
      deed: 'install_update',
    });
  } else if (update?.phase === 'waiting_for_resolve') {
    say('update', 'info', { key: 'update.waiting_for_resolve', values: { version } });
  } else if (now.appVersion !== '' && isOlder(now.appVersion, status.version)) {
    // This window was open during the update: it still is the old program.
    const text: Message = {
      key: 'update.reopen_detail',
      values: { version: status.version },
    };
    say('reopen', 'info', text, null, { label: 'update.reopen', deed: 'reopen' });
  }

  const order = { bad: 0, warn: 1, info: 2 };
  return found.sort((a, b) => order[a.level] - order[b.level]);
}

export function isPlace(place: Notice['place'], shown: Place | null): boolean {
  if (place === null || shown === null) {
    return false;
  }
  return typeof place === 'object' && typeof shown === 'object'
    ? place.project === shown.project
    : place === shown;
}
