import { locale } from './i18n/current.svelte';
// What a project shows at first sight: decisions only, no component.
import type { Apart, FileClass, Message, Presence, SyncReport, SyncState } from './agent';
import type { Project } from './api';
import { isSound } from './folders';
import type { MessageKey } from './i18n';
import { fileSize } from './manifest';
import { whenText } from './when';

export interface Amount {
  files: number;
  bytes: number;
}

/** The files of one class in one folder (`banc_agent::project::media`). */
export interface MediaGroup {
  class: FileClass;
  folder: string;
  here: Amount;
  away: Amount;
}

export interface Media {
  groups: MediaGroup[];
  /** Added or changed here since the last synchronization. */
  to_send: Amount;
  /** What the next one brings without anyone asking. */
  to_receive: Amount;
  /** `false`: nothing comes here unasked, on the workstation of a camera
   * assistant. Absent from an older agent. */
  arrives?: boolean;
}

// ------------------------------------------------------------------ tracks

export type TrackName = 'proxy' | 'original' | 'sound' | 'image';

/** A piece of a track, as wide as its files are heavy. */
export interface Block {
  bytes: number;
  here: boolean;
  /** `null`: several folders together. */
  folder: string | null;
}

export interface Track {
  name: TrackName;
  blocks: Block[];
  here: Amount;
  away: Amount;
  /** The same thing in words. */
  text: Message;
}

/** More blocks than this say nothing more, and get too thin to be seen. */
export const MAX_BLOCKS = 20;

const TRACKS: TrackName[] = ['proxy', 'original', 'sound', 'image'];

function trackOf(group: MediaGroup): TrackName | null {
  switch (group.class) {
    case 'proxy':
    case 'original':
      return group.class;
    case 'media':
      return isSound(group.folder) ? 'sound' : 'image';
    default:
      // The exports have their own tab.
      return null;
  }
}

const sum = (amounts: Amount[]): Amount => ({
  files: amounts.reduce((total, one) => total + one.files, 0),
  bytes: amounts.reduce((total, one) => total + one.bytes, 0),
});

/** Joins the two lightest neighbours of the same kind until they fit. What is
 * here never merges with what is not: a filled block must stay true. */
function fit(blocks: Block[], most: number): Block[] {
  const fitted = [...blocks];
  while (fitted.length > most) {
    let best = -1;
    let weight = Infinity;
    for (let at = 0; at + 1 < fitted.length; at += 1) {
      const [left, right] = [fitted[at]!, fitted[at + 1]!];
      if (left.here === right.here && left.bytes + right.bytes < weight) {
        best = at;
        weight = left.bytes + right.bytes;
      }
    }
    if (best === -1) {
      // Every other one is here: gathered on each side instead.
      return fit([...fitted.filter((one) => one.here), ...fitted.filter((one) => !one.here)], most);
    }
    fitted.splice(best, 2, { bytes: weight, here: fitted[best]!.here, folder: null });
  }
  return fitted;
}

/** `atNas`: the NAS has every file of the project. Otherwise nothing says
 * where an absent file is. */
function trackText(here: Amount, away: Amount, atNas: boolean): Message {
  if (away.files === 0) {
    return { key: 'media.here', values: { size: fileSize(here.bytes) } };
  }
  if (here.files === 0) {
    const values = { size: fileSize(away.bytes) };
    return { key: atNas ? 'media.at_nas' : 'media.away', values };
  }
  const values = { here: fileSize(here.bytes), away: fileSize(away.bytes) };
  return { key: atNas ? 'media.part_nas' : 'media.part_away', values };
}

export function tracks(media: Media, atNas: boolean): Track[] {
  return TRACKS.map((name) => {
    const groups = media.groups.filter((group) => trackOf(group) === name);
    const blocks = groups.flatMap(({ folder, here, away }) => [
      { bytes: here.bytes, here: true, folder },
      { bytes: away.bytes, here: false, folder },
    ]);
    const here = sum(groups.map((group) => group.here));
    const away = sum(groups.map((group) => group.away));
    return {
      name,
      blocks: fit(
        blocks.filter((block) => block.bytes > 0),
        MAX_BLOCKS,
      ),
      here,
      away,
      text: trackText(here, away, atNas),
    };
  }).filter((track) => track.here.files + track.away.files > 0);
}

export function isAllAtNas(project: Pick<Project, 'files' | 'at_depot'>): boolean {
  return project.files > 0 && project.at_depot >= project.files;
}

export interface Folder {
  /** `''`: at the root of the project. */
  name: string;
  files: number;
  bytes: number;
  here: number;
}

/** The folders of the project, as the table of the files shows them. */
export function folders(media: Media): Folder[] {
  const found = new Map<string, Folder>();
  for (const { folder, here, away } of media.groups) {
    const name = folder.split('/')[0] ?? '';
    const row = found.get(name) ?? { name, files: 0, bytes: 0, here: 0 };
    row.files += here.files + away.files;
    row.bytes += here.bytes + away.bytes;
    row.here += here.bytes;
    found.set(name, row);
  }
  return [...found.values()].sort((a, b) => b.bytes - a.bytes);
}

// ------------------------------------------------------------------ header

/** The people in a project, without this workstation. The same person on two
 * machines counts once. */
export function others(present: Presence[], project: number, me: number): Presence[] {
  const seen = new Set<string>();
  return present.filter((one) => {
    const counts = one.project === project && one.machine_id !== me && !seen.has(one.user);
    if (counts) {
      seen.add(one.user);
    }
    return counts;
  });
}

const LIST = () => new Intl.ListFormat(locale(), { style: 'long', type: 'conjunction' });

/** Why the project cannot be open here and there at once: Resolve would close
 * it. A person can settle each of these. */
function keptApart(present: Presence[], project: number, me: number): Message | null {
  const inside = present.filter((one) => one.project === project);
  const because = (apart: Apart) => inside.filter((one) => one.apart === apart);
  if (because('server').length > 0) {
    return { key: 'team.apart.server' };
  }
  for (const reason of ['agent', 'port'] as const) {
    const [one] = because(reason);
    if (one !== undefined) {
      return one.machine_id === me
        ? { key: `team.apart.${reason}_here` }
        : { key: `team.apart.${reason}`, values: { machine: one.machine, person: one.user } };
    }
  }
  return because('unknown').length > 0 ? { key: 'team.apart.unknown' } : null;
}

/** Who has this project open. It is information, never a lock. */
export function whoIsIn(present: Presence[], project: number, me: number): Message[] {
  const people = others(present, project, me);
  const messages: Message[] = [];
  if (people.length > 0) {
    const names = LIST().format(people.map((one) => one.user));
    const apart = keptApart(present, project, me);
    messages.push({
      key: apart === null ? 'team.present' : 'team.present_apart',
      values: { people: names, n: people.length },
    });
    if (apart !== null) {
      messages.push(apart);
    }
  }
  if (present.some((one) => one.project === project && one.machine_id === me)) {
    messages.push({ key: 'team.present_here' });
  }
  return messages;
}

/** What a synchronization would bring or take, without what it always leaves. */
function waiting(media: Media, report: SyncReport | null): { send: number; receive: number } {
  const left = (report?.issues ?? []).filter((issue) =>
    ['unfinished', 'archived'].includes(issue.kind),
  );
  return {
    send: Math.max(0, media.to_send.files - left.length),
    receive: media.to_receive.files,
  };
}

/** Beyond that, others may have worked since: only the date is told. */
const RECENT = 3600;

/** Where the project stands on this workstation, under its name. */
export function standing(
  state: SyncState | undefined,
  media: Media | null,
  now: number,
): Message | null {
  if (state === undefined) {
    if (media === null) {
      return null;
    }
    return media.to_receive.bytes > 0
      ? { key: 'projects.not_here', values: { size: fileSize(media.to_receive.bytes) } }
      : { key: 'projects.not_here_empty' };
  }
  if (state.at === null) {
    return null;
  }
  if (state.keep === 'nothing') {
    return { key: 'projects.offloaded' };
  }
  const left = media === null ? null : waiting(media, state.report);
  const settled =
    now - state.at < RECENT && state.failed === null && left?.send === 0 && left.receive === 0;
  return {
    key: settled ? 'projects.up_to_date' : 'projects.last_look',
    values: { when: whenText(state.at, now) },
  };
}

/** Three rounds of the session helper, which comes every 5 minutes. */
const ASLEEP_AFTER = 15 * 60;

/** Why a person would start a synchronization, and the words of the button. */
export interface SyncOffer {
  why: Message | null;
  action: MessageKey;
}

/**
 * Synchronizations start by themselves, regularly while Resolve is open, and
 * on news of the others otherwise. Offered to a person only when none will come
 * soon, or when the last one left something.
 */
export function syncOffer(
  state: SyncState | undefined,
  media: Media | null,
  resolveOpen: boolean,
  now: number,
): SyncOffer | null {
  if (state === undefined) {
    return { why: null, action: 'projects.sync_first' };
  }
  if (state.failed !== null) {
    // The reason is shown with the failure.
    return { why: null, action: 'projects.sync_retry' };
  }
  const issues = state.report?.issues ?? [];
  if (issues.some((issue) => issue.kind === 'failed')) {
    return { why: { key: 'projects.offer.issues' }, action: 'projects.sync_retry' };
  }
  if (state.report?.offload?.waiting) {
    // Files wait for the NAS, and are named with the choice.
    return { why: null, action: 'projects.sync_retry' };
  }
  if (resolveOpen) {
    const quiet = state.at !== null && now - state.at > ASLEEP_AFTER;
    return quiet
      ? {
          why: { key: 'projects.offer.asleep' },
          action: 'projects.sync_now',
        }
      : null;
  }
  if (media === null) {
    return null;
  }
  const found = waiting(media, state.report);
  // Those of the others come by themselves, unless the notice was missed.
  const receive = state.at !== null && now - state.at > ASLEEP_AFTER ? found.receive : 0;
  const { send } = found;
  const action = 'projects.sync_now';
  if (send > 0 && receive > 0) {
    return { why: { key: 'projects.offer.both', values: { n: send, m: receive } }, action };
  }
  if (send > 0) {
    return { why: { key: 'projects.offer.send', values: { n: send } }, action };
  }
  if (receive > 0) {
    const values = { n: receive, size: fileSize(media.to_receive.bytes) };
    return { why: { key: 'projects.offer.receive', values }, action };
  }
  return null;
}

// --------------------------------------------------------------- the choice

/** The project to show: the last one chosen, if it is still there. */
export function chosenProject(projects: Project[], last: number | null): Project | null {
  const active = projects.filter((project) => project.archived_at == null);
  return active.find((project) => project.id === last) ?? active[0] ?? null;
}
