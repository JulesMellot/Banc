// What this workstation keeps of a project: decisions only, no component.
// The agent decides what goes and what comes (`banc_agent::project::keep`).
import type { FileClass, KeptFile, SyncReport, SyncState, VolumeSpace } from './agent';
import type { Amount, Media } from './project';

export type Keep = 'everything' | 'proxies' | 'nothing';

export const KEEPS: Keep[] = ['everything', 'proxies', 'nothing'];

const GB = 1024 ** 3;

/** The same as `banc_proto::project::Keep::wants`. */
export function wants(keep: Keep, of: FileClass): boolean {
  return keep === 'everything' || (keep === 'proxies' && (of === 'proxy' || of === 'media'));
}

/** The choice made here. `null`: the project never came here. */
export function kept(state: SyncState | undefined): Keep | null {
  return state === undefined ? null : (state.keep ?? 'proxies');
}

/** The space a project takes here with this choice. */
export function sizeWith(media: Media, keep: Keep): number {
  return media.groups
    .filter((group) => wants(keep, group.class))
    .reduce((sum, group) => sum + group.here.bytes + group.away.bytes, 0);
}

const add = (all: Amount, one: Amount): Amount => ({
  files: all.files + one.files,
  bytes: all.bytes + one.bytes,
});

/** What a choice changes on this workstation, before it is made. */
export interface Change {
  frees: Amount;
  fetches: Amount;
  /** Whether what comes fits, with what always stays free. `null`: unknown. */
  fits: boolean | null;
}

/** What a disk always keeps free (`banc_agent::project::keep::reserve`). */
function reserve(total: number): number {
  return Math.min(total / 10, 50 * GB);
}

export function change(media: Media, to: Keep, space: VolumeSpace | null): Change {
  const none = { files: 0, bytes: 0 };
  const frees = media.groups
    .filter((group) => !wants(to, group.class))
    .reduce((sum, group) => add(sum, group.here), none);
  const fetches = media.groups
    .filter((group) => wants(to, group.class))
    .reduce((sum, group) => add(sum, group.away), none);
  const fits =
    space === null || fetches.bytes === 0
      ? null
      : fetches.bytes <= space.available - reserve(space.total);
  return { frees, fetches, fits };
}

/** What the last synchronization says of the choice. */
export interface Followed {
  freed: Amount;
  /** Among them, those that only the NAS has now. */
  alone: number;
  stays: Amount;
  /** Some of them go later by themselves. */
  waiting: boolean;
  /** The first ones of those that stay. */
  named: KeptFile[];
  /** Not fetched: the disk has no room for them. */
  leftOut: Amount;
}

export function followed(report: SyncReport | null): Followed | null {
  const offload = report?.offload ?? null;
  const found: Followed = {
    freed: { files: offload?.files ?? 0, bytes: offload?.bytes ?? 0 },
    alone: offload?.alone ?? 0,
    stays: { files: offload?.kept_files ?? 0, bytes: offload?.kept_bytes ?? 0 },
    waiting: offload?.waiting ?? false,
    named: offload?.kept ?? [],
    leftOut: { files: report?.left_out ?? 0, bytes: report?.left_out_bytes ?? 0 },
  };
  const something = found.freed.files + found.stays.files + found.leftOut.files > 0;
  return something ? found : null;
}
