// "Il reste à faire": what only a person can do on this workstation. What Banc
// is doing by itself is not in it, and a line leaves once it is done.
import {
  asksForDisk,
  isCamera,
  libraryOffered,
  needsPerson,
  resolveNotice,
  type AgentStatus,
  type DiskList,
  type LibraryState,
  type ResolveSettings,
} from './agent';
import { libraryNotice } from './notices';

export type Todo = 'disk' | 'resolve' | 'packages' | 'settings' | 'library';

export interface Setup {
  status: AgentStatus;
  /** `null` until they were asked. */
  disks: DiskList | null;
  settings: ResolveSettings | null;
  library: LibraryState | null;
  silent: boolean;
  /** This workstation has just joined, and was never seen ready. */
  fresh: boolean;
}

/** Banc is at it, and says so on the line of Resolve. */
const BY_ITSELF = ['downloading', 'waiting_for_resolve', 'installing'];

/** In the order in which they are done. */
export function todo(now: Setup): Todo[] {
  const { status, settings, library } = now;
  const found: Todo[] = [];
  const works = status.enrollment !== null && status.enrollment.machine_role !== 'depot';
  // Nobody edits there: neither Resolve nor its library are asked for.
  const edits = works && !isCamera(status.enrollment);
  const packages = status.packages?.packages ?? [];
  const resolve = edits && resolveNotice(status) !== null;
  const absent = (status.inventory.resolve ?? null) === null;
  const phase = status.packages?.resolve_installer?.phase ?? '';
  if (works) {
    if (now.disks !== null && status.volume?.state !== 'ready' && asksForDisk(now.disks)) {
      found.push('disk');
    }
    if (resolve && !BY_ITSELF.includes(phase)) found.push('resolve');
  }
  if (packages.some((item) => item.state === 'manual')) found.push('packages');
  if (edits) {
    // Nothing to set without Resolve, as on the laptop of a shoot.
    const waits = !absent && needsPerson(settings);
    if (waits) found.push('settings');
    // Opening Resolve is what links it, the first time. Not before the rest:
    // it would only have to be closed again.
    const toOpen =
      now.fresh && !resolve && !waits && libraryWaits(status) && !joinedOrSaid(library);
    // The volume comes first, and Banc says so there.
    const asks = libraryNotice(library, now.silent) !== null;
    const other = library?.state === 'blocked' || library?.state === 'volume_needed';
    if (toOpen || (asks && !other)) found.push('library');
  }
  return found;
}

const libraryWaits = (status: AgentStatus) => status.tunnel === 'waiting_for_resolve';
const joinedOrSaid = (library: LibraryState | null) =>
  library !== null && library.state !== 'resolve_closed';

/** Whether nothing is left, neither for the person nor for Banc. */
export function isSettled(now: Setup): boolean {
  const { status, settings, library } = now;
  if (status.enrollment?.connection !== 'connected') return false;
  if (status.enrollment.machine_role === 'depot') return true;
  if (isCamera(status.enrollment)) {
    return status.volume?.state === 'ready' && todo(now).length === 0;
  }
  const linked = !libraryOffered(status.tunnel ?? 'off') || library?.state === 'joined';
  return (
    status.volume?.state === 'ready' &&
    resolveNotice(status) === null &&
    (settings?.state === 'ready' || settings?.state === 'confirmed') &&
    linked &&
    todo(now).length === 0
  );
}

/** The disk to use without asking, right after joining: there is no other. */
export function onlyDisk(list: DiskList): string | null {
  return list.volume === 'absent' && list.disks.length === 1 ? list.disks[0]!.id : null;
}
