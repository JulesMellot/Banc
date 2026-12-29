// What stands between a project and its archive, in words. The server decides
// (`banc_server::archive::rules`): the page only says it.
import type { Message } from './agent';
import type { ManifestView } from './api';
import { fileSize } from './manifest';

/** Contents: how many, how big, and the names of the first ones. */
export interface ContentGroup {
  files: number;
  bytes: number;
  names: string[];
}

/** Where a project stands before it is archived. */
export interface ArchiveStanding {
  /** Not at the depot yet, but a workstation has them. */
  waiting: ContentGroup;
  /** Files of the project that nobody has. */
  missing: ContentGroup;
  /** Old contents that nobody has any more. */
  lost: ContentGroup;
  rendering: number;
  /** Who has it open in Resolve. */
  open: string[];
  version:
    | { state: 'not_needed' }
    | { state: 'matches'; number: number; published_at: number }
    | { state: 'unsure'; last: { number: number; published_at: number } | null };
  /** Clips made from proxies, whose originals Resolve never got. */
  on_proxies: number;
  /** Renders that archiving cancels. */
  queued: number;
  /** Workstations that are off and hold files of the project. */
  away: string[];
}

/** What the admin read and agreed to. */
export interface Agreed {
  lost: boolean;
  without_version: boolean;
  on_proxies: boolean;
}

/** The same, as the server reads it. */
export interface Agreement {
  /** How many old contents were announced as lost: with one more, it refuses. */
  lost: number;
  without_version: boolean;
  /** The same, of the clips on their proxies. */
  on_proxies: number;
}

export function agreement(standing: ArchiveStanding, agreed: Agreed): Agreement {
  return {
    lost: agreed.lost ? standing.lost.files : 0,
    without_version: agreed.without_version,
    on_proxies: agreed.on_proxies ? standing.on_proxies : 0,
  };
}

export interface Note extends Message {
  names: string[];
}

/** What happens on the workstations once it is archived. Only what was
 * published counts: a draft is not signed. */
export function offloadNote(view: ManifestView | null): Message {
  const alone = view?.published?.manifest.limits?.free_archived ?? false;
  return { key: alone ? 'archive.offload.alone' : 'archive.offload.by_hand' };
}

function group(key: 'waiting' | 'missing' | 'lost', content: ContentGroup): Note[] {
  if (content.files === 0) {
    return [];
  }
  return [
    {
      key: `archive.${key}`,
      values: { files: content.files, size: fileSize(content.bytes) },
      names: content.names,
    },
  ];
}

/** What has to end first. Empty: the project can be archived. */
export function blockers(standing: ArchiveStanding): Note[] {
  const notes = [...group('waiting', standing.waiting), ...group('missing', standing.missing)];
  if (standing.rendering > 0) {
    notes.push({ key: 'archive.rendering', names: [] });
  }
  if (standing.open.length > 0) {
    notes.push({ key: 'archive.open', values: { people: standing.open.join(', ') }, names: [] });
  }
  return notes;
}

/** What the archive goes without, if the admin agrees. */
export function toAgree(standing: ArchiveStanding): { what: keyof Agreed; note: Note }[] {
  const asked: { what: keyof Agreed; note: Note }[] = group('lost', standing.lost).map((note) => ({
    what: 'lost',
    note,
  }));
  if (standing.version.state === 'unsure') {
    const last = standing.version.last;
    asked.push({
      what: 'without_version',
      note: last
        ? { key: 'archive.version_unsure', values: { number: last.number }, names: [] }
        : { key: 'archive.version_none', names: [] },
    });
  }
  if (standing.on_proxies > 0) {
    const values = { n: standing.on_proxies };
    asked.push({ what: 'on_proxies', note: { key: 'archive.on_proxies', values, names: [] } });
  }
  return asked;
}

/** Good to know, and nothing to answer. */
export function goodToKnow(standing: ArchiveStanding): Note[] {
  const notes: Note[] = [];
  if (standing.version.state === 'matches') {
    const { number } = standing.version;
    notes.push({ key: 'archive.version_matches', values: { number }, names: [] });
  }
  if (standing.queued > 0) {
    notes.push({ key: 'archive.queued', values: { renders: standing.queued }, names: [] });
  }
  if (standing.away.length > 0) {
    notes.push({ key: 'archive.away', values: { machines: standing.away.join(', ') }, names: [] });
  }
  return notes;
}
