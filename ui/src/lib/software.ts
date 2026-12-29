// The page of the software: what waits to be published, and who has what.
import type { Message } from './agent';
import type {
  Machine,
  MachinePackages,
  ManifestDraft,
  ManifestView,
  Os,
  Package,
  PackageBuild,
  PackageReport,
  RequiredResolve,
  StoredFile,
} from './api';
import { SYSTEMS, withInstaller } from './manifest';
import { activeMachines } from './overview';
import { accepts } from './switchover';

export type Change =
  | { of: 'package'; id: string; version: string; how: 'added' | 'changed' | 'removed' }
  | { of: 'resolve' | 'resolve_next'; version: string; how: 'changed' | 'removed' }
  | { of: 'limits' }
  /** The workstations free the archived projects by themselves, or not any more. */
  | { of: 'free_archived'; how: 'changed' | 'removed' }
  /** The server says that something changed, and this page does not see what. */
  | { of: 'unknown' };

/** The same content, whether what is empty was written or left out. */
function plain(value: unknown): string {
  return JSON.stringify(value, (_, part: unknown) => {
    if (part === null || part === false || (Array.isArray(part) && part.length === 0)) {
      return undefined;
    }
    if (typeof part === 'object' && !Array.isArray(part)) {
      const entries = Object.entries(part as object).sort(([a], [b]) => (a < b ? -1 : 1));
      return Object.fromEntries(entries);
    }
    return part;
  });
}
const same = (a: unknown, b: unknown) => plain(a ?? {}) === plain(b ?? {});

/** What the next publication changes on the workstations. The server says
 * whether there is one at all. */
export function changes(view: ManifestView): Change[] {
  if (!view.changed) {
    return [];
  }
  const now: ManifestDraft = view.published?.manifest ?? { resolve: null, packages: [] };
  const { draft } = view;
  const found: Change[] = [];
  for (const of of ['resolve', 'resolve_next'] as const) {
    const [before, after] = [now[of], draft[of]];
    if (!same(before, after)) {
      const planned = (after ?? before)!;
      const version = 'resolve' in planned ? planned.resolve.version : planned.version;
      found.push({ of, version, how: after ? 'changed' : 'removed' });
    }
  }
  for (const item of draft.packages) {
    const before = now.packages.find((other) => other.id === item.id);
    if (!before || !same(before, item)) {
      const how = before ? 'changed' : 'added';
      found.push({ of: 'package', id: item.id, version: item.version, how });
    }
  }
  for (const { id, version } of now.packages) {
    if (!draft.packages.some((item) => item.id === id)) {
      found.push({ of: 'package', id, version, how: 'removed' });
    }
  }
  const { free_archived: before, ...others } = now.limits ?? {};
  const { free_archived: after, ...next } = draft.limits ?? {};
  if (!same(others, next)) {
    found.push({ of: 'limits' });
  }
  if ((before ?? false) !== (after ?? false)) {
    found.push({ of: 'free_archived', how: after ? 'changed' : 'removed' });
  }
  return found.length > 0 ? found : [{ of: 'unknown' }];
}

/** The systems of a software. `null`: all of them. */
export function systemsOf(builds: PackageBuild[]): Os[] | null {
  const found = SYSTEMS.filter((os) => builds.some((build) => build.os === os));
  return found.length === SYSTEMS.length ? null : found;
}

/** The machines that Resolve runs on: a NAS installs nothing. */
export function stations(machines: Machine[]): Machine[] {
  return activeMachines(machines).filter((machine) => machine.role !== 'depot');
}

export interface Station {
  machine: Machine;
  /** `null`: this machine said nothing about it yet. */
  item: PackageReport | null;
}

/** Where each workstation stands with a package. */
export function stationsOf(id: string, machines: Machine[], grid: MachinePackages[]): Station[] {
  return stations(machines).map((machine) => ({
    machine,
    item:
      grid
        .find((line) => line.machine_id === machine.id)
        ?.report.packages.find((item) => item.id === id) ?? null,
  }));
}

export interface Tally {
  ready: number;
  total: number;
  failed: number;
}

/** Without the workstations it is not made for. */
export function tally(list: Station[]): Tally {
  const concerned = list.filter(({ item }) => item?.state !== 'unavailable');
  const count = (state: PackageReport['state']) =>
    concerned.filter(({ item }) => item?.state === state).length;
  return { ready: count('installed'), total: concerned.length, failed: count('failed') };
}

/** Neither a NAS nor a camera assistant has Resolve, and Banc asks none of them for it. */
export const usesResolve = (machine: Machine): boolean =>
  machine.role !== 'depot' && !(machine.role === 'workstation' && machine.person_role === 'camera');

/** Workstations on the version of Resolve that is asked for. One that did not
 * report under this version is not counted as ready. */
export function resolveTally(version: string, machines: Machine[], grid: MachinePackages[]): Tally {
  const list = stations(machines).filter(usesResolve);
  const ready = list.filter((machine) => {
    const report = grid.find((line) => line.machine_id === machine.id)?.report;
    return report?.resolve_required === version && !report.resolve_mismatch && machine.resolve;
  });
  return { ready: ready.length, total: list.length, failed: 0 };
}

/** Every variant that a draft gives a file to. */
function buildsOf(draft: ManifestDraft): PackageBuild[] {
  return [
    ...(draft.resolve?.builds ?? []),
    ...(draft.resolve_next?.resolve.builds ?? []),
    ...draft.packages.flatMap((item) => item.builds),
  ];
}

/** Who uses a file: the server refuses to delete it meanwhile. */
export function usedBy(file: StoredFile, view: ManifestView): boolean {
  const drafts = [view.draft, ...(view.published ? [view.published.manifest] : [])];
  return drafts.some((draft) =>
    buildsOf(draft).some((build) => build.file?.blake3 === file.blake3),
  );
}

/** Puts a package in the draft, in place of the one it was. */
export function withPackage(draft: ManifestDraft, item: Package, before = item.id): ManifestDraft {
  const known = draft.packages.some((other) => other.id === before);
  const packages = known
    ? draft.packages.map((other) => (other.id === before ? item : other))
    : [...draft.packages, item];
  return { ...draft, packages };
}

export function withoutPackage(draft: ManifestDraft, id: string): ManifestDraft {
  return { ...draft, packages: draft.packages.filter((item) => item.id !== id) };
}

/** Where an installer of Resolve goes: with the version of today, with the one
 * planned, or nowhere until a person decides. */
export function installerPlace(
  draft: ManifestDraft,
  version: string,
): 'now' | 'next' | 'later' | 'nobody_asks' {
  if (!draft.resolve) {
    return 'nobody_asks';
  }
  if (accepts(draft.resolve.version, version)) {
    return 'now';
  }
  const next = draft.resolve_next?.resolve.version;
  return next !== undefined && accepts(next, version) ? 'next' : 'later';
}

/** One more installer. The version asked for does not change. */
export function resolveWith(
  resolve: RequiredResolve | null,
  version: string,
  build: PackageBuild,
): RequiredResolve {
  const before = resolve ?? { version };
  return { ...before, builds: withInstaller(before.builds ?? [], build.os, build) };
}

/** An installer for the change of version to come. */
export function planned(draft: ManifestDraft, build: PackageBuild): ManifestDraft {
  const next = draft.resolve_next;
  return next
    ? {
        ...draft,
        resolve_next: { ...next, resolve: resolveWith(next.resolve, next.resolve.version, build) },
      }
    : draft;
}

/** A change in a few words, for the bar that offers to publish. */
export function changeText(change: Change): Message {
  switch (change.of) {
    case 'package':
      return {
        key: change.how === 'removed' ? 'change.package_removed' : 'change.package',
        values: { name: change.id, version: change.version },
      };
    case 'resolve':
    case 'resolve_next':
      return {
        key: change.how === 'removed' ? `change.${change.of}_removed` : `change.${change.of}`,
        values: { version: change.version },
      };
    case 'free_archived':
      return {
        key: change.how === 'removed' ? 'change.free_archived_removed' : 'change.free_archived',
      };
    default:
      return { key: `change.${change.of}` };
  }
}

/** Nothing is planned any more. */
export function withoutChange(draft: ManifestDraft): ManifestDraft {
  const next = { ...draft };
  delete next.resolve_next;
  return next;
}
