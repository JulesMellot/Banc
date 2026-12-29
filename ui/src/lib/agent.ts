// The window's commands (ui/src-tauri/src), typed.
// They return the agent's state or throw { code, message }.
import { invoke } from '@tauri-apps/api/core';

import type {
  Manifest,
  MachineRole,
  FileRevision,
  FileSummary,
  PersonRole,
  Project,
  ProjectTemplate,
  WorkstationReport,
} from './api';
import type { ExistingAnswer, ExistingStep } from './existing';
import { foldersOf } from './folders';
import type { Clip } from './find';
import type { Keep } from './keep';
import type { Media } from './project';
import { hasMessage, type MessageKey } from './i18n';
import type { PeerWay, Way } from './link';
import { fileSize } from './manifest';
import type { TimelineAnswer, TimelineChoice } from './timeline';
import { whenText } from './when';

export type ConnectionState = 'connecting' | 'connected' | 'revoked';

export interface Inventory {
  hostname: string;
  os_version: string;
  resolve: { edition: 'studio' | 'free' | null; version: string } | null;
}

export interface Enrollment {
  server: string;
  machine_id: number;
  name: string;
  machine_role: MachineRole;
  /** Read it through `personOf`. */
  person_role: PersonRole;
  /** A role that an older Banc does not know: `person_role` is then what
   * comes closest (`banc_proto::machine::person`). */
  person_role_exact?: string;
  admin_fingerprint: string;
  connection: ConnectionState;
}

/** Who works here. */
export const personOf = (enrollment: Enrollment): PersonRole =>
  enrollment.person_role_exact === 'camera' ? 'camera' : enrollment.person_role;

/** Whether this workstation is that of a camera assistant: cards to copy, and
 * no Resolve. */
export const isCamera = (enrollment: Enrollment | null): boolean =>
  enrollment !== null && enrollment.machine_role !== 'depot' && personOf(enrollment) === 'camera';

/** Whoever decides what the team no longer needs. The server checks it too. */
export const mayRetire = (role: PersonRole): boolean => role === 'admin' || role === 'editor';

export type UpdatePhase =
  | 'pending'
  | 'checking'
  | 'up_to_date'
  | 'available'
  | 'downloading'
  | 'waiting_for_resolve'
  | 'installing'
  | 'failed'
  | 'unknown';

export interface UpdateStatus {
  phase: UpdatePhase;
  version: string | null;
  error: string | null;
}

/** The way to the shared library (`banc_proto::local::TunnelState`). */
export type TunnelState =
  | 'off'
  | 'waiting_for_resolve'
  | 'open'
  | 'port_taken'
  | 'port_failed'
  | 'server_unreachable'
  | 'database_unreachable'
  | 'held'
  | 'unknown';

export interface AgentStatus {
  version: string;
  enrollment: Enrollment | null;
  inventory: Inventory;
  packages?: WorkstationReport | null;
  update?: UpdateStatus | null;
  tunnel?: TunnelState;
  /** Round trip to the server. Absent from an older agent. */
  latency_ms?: number | null;
  /** How the open links travel. Absent from an older agent. */
  ways?: { server: Way | null; peers: PeerWay[] } | null;
  /** Absent from an older agent. */
  volume?: VolumeStatus;
  /** Bytes a second that the NAS takes now. Absent from an older agent. */
  to_depot?: number | null;
}

/** Where the Banc volume stands (`banc_proto::local::VolumeState`). */
export type VolumeState = 'absent' | 'ready' | 'missing' | 'unknown';

export interface VolumeStatus {
  state: VolumeState;
  /** The name of its disk, when Banc knows it. */
  disk?: string | null;
}

/** A disk that can hold the Banc volume. */
export interface Disk {
  id: string;
  name: string;
  free: number;
  total: number;
  internal: boolean;
}

/** `disks` is empty once the volume exists. */
export interface DiskList {
  volume: VolumeState;
  disks: Disk[];
  preferred: string | null;
}

/**
 * Whether the first synchronization has to ask for a disk. One disk is no
 * question, and neither is a volume that exists, even with its disk away.
 */
export function asksForDisk(list: DiskList): boolean {
  return list.volume === 'absent' && list.disks.length > 1;
}

/** What to say while the disk of the volume is not connected. */
export function volumeWarning(volume: VolumeStatus | undefined): Message | null {
  if (volume?.state !== 'missing') {
    return null;
  }
  return volume.disk
    ? { key: 'volume.missing_disk', values: { disk: volume.disk } }
    : { key: 'volume.missing' };
}

/** What the window says of Resolve's version, and what a person can do. */
export interface ResolveNotice {
  lines: Message[];
  action: MessageKey | null;
  byHand: boolean;
  percent: number | null;
}

/** `null` while the version fits. */
export function resolveNotice(status: AgentStatus): ResolveNotice | null {
  const report = status.packages ?? null;
  const installer = report?.resolve_installer ?? null;
  const installed = status.inventory.resolve?.version ?? null;
  const required = report?.resolve_required ?? null;
  const notice: ResolveNotice = { lines: [], action: null, byHand: false, percent: null };
  if (installer?.phase === 'restart_needed') {
    notice.lines.push({ key: 'resolve_installer.phase.restart_needed' });
    return notice;
  }
  if (!report?.resolve_mismatch || required === null) {
    if (installed !== null || report === null) return null;
    notice.lines.push({ key: 'resolve_installer.absent_free' });
    return notice;
  }
  notice.lines.push(
    installed === null
      ? { key: 'resolve_installer.absent', values: { required } }
      : { key: 'resolve_installer.wrong', values: { installed, required } },
  );
  // An older agent does not say more.
  const phase = installer?.phase ?? 'no_installer';
  if (installer && phase === 'failed') {
    const key = `resolve_installer.fault.${installer.fault ?? ''}`;
    notice.lines.push(
      hasMessage(key)
        ? { key, values: { number: installer.number ?? '', required } }
        : { key: 'resolve_installer.fault.other' },
    );
    notice.action = 'resolve_installer.retry';
    notice.byHand = installer.by_hand ?? false;
    if (notice.byHand) notice.lines.push({ key: 'resolve_installer.by_hand' });
  } else if (phase !== 'unknown' && phase !== 'failed') {
    const percent = installer?.percent ?? 0;
    notice.lines.push({ key: `resolve_installer.phase.${phase}`, values: { required, percent } });
    if (phase === 'ready') notice.action = 'resolve_installer.install';
    if (phase === 'downloading') notice.percent = percent;
  }
  return notice;
}

export interface SyncProgress {
  done: number;
  total: number;
  path: string;
}

/** Of a whole project (`banc-agent project sync` and `keep`). */
export interface FolderProgress extends SyncProgress {
  /** Files are being deleted here, not sent nor received. */
  frees?: boolean;
}

/** For the texts. */
export function progressValues({ done, total, path }: SyncProgress) {
  return { done, total, path };
}

export type IssueKind =
  'bad_name' | 'damaged' | 'busy' | 'unfinished' | 'source_renders' | 'failed' | 'archived';

export interface SyncReport {
  folder: string;
  published: number;
  received: number;
  on_demand: number;
  on_demand_bytes: number;
  conflicts: { path: string; kept_as: string }[];
  issues: { path: string; kind: IssueKind; detail: string }[];
  /** Wanted here, and not fetched: the disk has no room. */
  left_out?: number;
  left_out_bytes?: number;
  /** What was deleted here to follow the choice, and what stays. */
  offload?: Offload | null;
}

/** `banc_agent::project::keep::Offload`. */
export interface Offload {
  files: number;
  bytes: number;
  /** Among them, those that only the NAS has now. */
  alone: number;
  /** The first ones that stay. */
  kept: KeptFile[];
  kept_files: number;
  kept_bytes: number;
  /** Something may go later without anyone. */
  waiting: boolean;
}

/** What Banc needs in Resolve's preferences (`banc_resolve::preferences`). */
export type ResolveSettings =
  | {
      state:
        | 'ready'
        | 'volume_missing'
        | 'resolve_missing'
        | 'never_started'
        | 'resolve_open'
        | 'confirmed';
    }
  | {
      state: 'manual';
      reason: 'unsupported' | 'unknown_format' | 'conflict' | 'read_only' | 'no_backup' | 'io';
      root: string;
      mapped: string;
    };

/** Whether something in Resolve's preferences waits for the user. */
export function needsPerson(settings: ResolveSettings | null): boolean {
  return settings !== null && ['never_started', 'resolve_open', 'manual'].includes(settings.state);
}

/** How the last synchronizations of a project went here, by hand or not. */
export interface SyncState {
  /** Unix seconds of the last one that went to its end, with its report. */
  at: number | null;
  report: SyncReport | null;
  /** What this workstation keeps, once someone chose. */
  keep?: Keep;
  /** Set when a later one failed. */
  failed: { at: number; code: string } | null;
  /** Those of the last days, the latest last. */
  conflicts: { at: number; path: string; kept_as: string }[];
}

/** Where the opening in Resolve is (`banc-session open`). */
export type OpenProgress =
  | { state: 'synchronizing'; done: number; total: number }
  | { state: 'starting_resolve' | 'connecting' | 'opening' }
  | { state: 'waiting'; by: string };

/** How it ended. */
export type OpenResult =
  | {
      state: 'opened';
      name: string;
      created: boolean;
      refused: ('resolution' | 'frame_rate' | 'color' | 'cache' | 'stills' | 'render')[];
      unchecked: boolean;
      duplicate: string | null;
      /** The version it was made from, when the library had lost it. */
      restored?: number | null;
      /** Folders left on another system's disk. */
      kept?: ('cache' | 'stills')[];
    }
  | { state: 'blocked'; reason: string; detail: string[] };

/** A key in the catalogues with its values. */
export interface Message {
  key: MessageKey;
  values?: Record<string, string | number>;
}

export function openProgress(progress: OpenProgress | null): Message {
  if (progress === null) {
    return { key: 'open.progress.synchronizing' };
  }
  switch (progress.state) {
    case 'synchronizing':
      return progress.total > 0
        ? { key: 'open.progress.files', values: { done: progress.done, total: progress.total } }
        : { key: 'open.progress.synchronizing' };
    case 'waiting':
      return { key: 'open.progress.waiting', values: { by: progress.by } };
    default:
      return { key: `open.progress.${progress.state}` };
  }
}

/** What keeps the project closed, in words. */
export function openBlock(result: Extract<OpenResult, { state: 'blocked' }>): Message {
  const [first = ''] = result.detail;
  const keys: Record<string, string> = {
    error: `error.${first}`,
    library: `library.blocked.${first}`,
  };
  const key = keys[result.reason] ?? `open.blocked.${result.reason}`;
  return hasMessage(key)
    ? { key, values: { detail: result.detail.join(', ') } }
    : { key: 'error.unknown' };
}

/** What to tell once the project is open. */
export function openNotes(
  result: Extract<OpenResult, { state: 'opened' }>,
  project: Pick<Project, 'name' | 'layout'>,
): Message[] {
  const notes: Message[] = [];
  if (result.duplicate !== null) {
    notes.push({ key: 'open.duplicate', values: { name: result.duplicate } });
  }
  if (result.restored != null) {
    notes.push({ key: 'open.restored', values: { number: result.restored } });
  }
  if (result.name !== project.name) {
    notes.push({ key: 'open.other_name', values: { name: result.name } });
  }
  if (result.unchecked) {
    notes.push({ key: 'open.unchecked' });
  }
  if (result.created) {
    notes.push({ key: 'open.by_hand', values: { folder: foldersOf(project).media } });
    notes.push({ key: 'open.collaboration' });
  }
  if (result.kept?.includes('cache')) {
    notes.push({ key: 'open.kept_cache' });
  } else if (result.kept?.includes('stills')) {
    notes.push({ key: 'open.kept_stills' });
  }
  return notes;
}

/** A workstation whose Banc does not know the numbered folders. The server
 * does not show it the projects that have them. */
export interface Behind {
  user: string;
  machine: string;
}

export interface ProjectList {
  projects: Project[];
  behind: Behind[];
}

/** Who will not see a new project, or does not see this one. */
export function behindText(behind: Behind[], what: 'new' | 'this'): Message | null {
  if (behind.length === 0) {
    return null;
  }
  const names = behind.map(({ user, machine }) => (user ? `${machine} (${user})` : machine));
  return {
    key: `projects.behind_${what}`,
    values: { n: behind.length, machines: names.join(', ') },
  };
}

/** Why a workstation cannot have a project open with others: its Banc is too
 * old, the server is, or its Resolve listens elsewhere than expected. */
export type Apart = 'agent' | 'server' | 'port' | 'unknown';

/** A workstation that has a project open in Resolve. */
export interface Presence {
  project: number;
  machine_id: number;
  user: string;
  machine: string;
  /** Absent: nothing known against it. */
  apart?: Apart;
}

/** A workstation in the library whose Resolve is older than another there. */
export interface OlderResolve {
  machine_id: number;
  user: string;
  machine: string;
  version: string;
  newer_machine: string;
  newer_version: string;
}

export interface People {
  present: Presence[];
  older: OlderResolve[];
}

/** About the files deleted here to free some space, when the project opens. */
export type FreedChoice = 'fetch' | 'leave';

export type FileClass = 'original' | 'export' | 'proxy' | 'media';

/** A file that stays, and why (`banc_agent::project::free::Reason`). */
export interface KeptFile {
  path: string;
  size: number;
  reason: string;
  /** The machine to switch on. */
  machine: string | null;
}

export interface VolumeSpace {
  available: number;
  total: number;
  /** When each project was last open here, in Unix seconds, to the day. */
  opened: Record<string, number>;
}

/** The files that stay, by reason and by machine to switch on. */
export function keptGroups(kept: KeptFile[]): (Message & { id: string; files: KeptFile[] })[] {
  const groups = new Map<string, KeptFile[]>();
  for (const file of kept) {
    const id = `${file.reason} ${file.machine ?? ''}`;
    groups.set(id, [...(groups.get(id) ?? []), file]);
  }
  return [...groups].map(([id, files]) => {
    const { reason, machine } = files[0]!;
    const key = `free.kept.${reason}`;
    return {
      id,
      files,
      key: hasMessage(key) ? key : 'free.kept.unknown',
      values: { n: files.length, machine: machine ?? '' },
    };
  });
}

/** Below this share of free space, the window warns. */
const LOW_SPACE = 0.1;
/** Days without opening a project before its space is offered. */
const OLD_DAYS = 30;

export function isLow(space: VolumeSpace | null): boolean {
  return space !== null && space.total > 0 && space.available < space.total * LOW_SPACE;
}

/** Nothing is offered for a project whose last opening is not known. */
export function isOld(space: VolumeSpace | null, project: string, now: number): boolean {
  const opened = space?.opened[project];
  return opened !== undefined && now - opened >= OLD_DAYS * 24 * 3600;
}

/** Above this, sharing a project in Resolve gets slow (section 12 of the plan). */
export const MAX_LATENCY_MS = 40;

/** What may disturb the shared projects at this moment. */
export function linkWarnings(status: AgentStatus): Message[] {
  const tunnel = status.tunnel ?? 'off';
  const cut = tunnel === 'open' && status.enrollment?.connection === 'connecting';
  if (cut || tunnel === 'server_unreachable' || tunnel === 'database_unreachable') {
    return [{ key: 'team.library_lost' }];
  }
  const ms = status.latency_ms ?? 0;
  return libraryOffered(tunnel) && ms > MAX_LATENCY_MS
    ? [{ key: 'team.latency', values: { ms } }]
    : [];
}

/** Where this user stands with the shared library (`banc-session library`). */
export type LibraryState = { prepared: boolean } & (
  | {
      state:
        | 'off'
        | 'joined'
        | 'resolve_closed'
        | 'settings_pending'
        | 'not_declared'
        | 'project_open'
        | 'project_not_saved'
        | 'not_selected'
        | 'volume_needed';
    }
  | {
      state: 'blocked';
      reason: 'port_taken' | 'port_failed' | 'server_unreachable' | 'database_unreachable';
    }
  | { state: 'unverified'; reason: string }
);

export type LibraryStep = 'look' | 'when_idle' | 'close_project' | 'confirm';

export interface LibraryValues {
  name: string;
  address: string;
  user: string;
  password: string;
}

/** Whether there is a library to join at the end of the tunnel. */
export function libraryOffered(tunnel: TunnelState): boolean {
  return tunnel !== 'off' && tunnel !== 'unknown';
}

/**
 * Whether to look again in a moment, once a look ended. `library` is null if
 * none succeeded yet. `tunnel` is its state now: it may have changed during
 * the look, or miss that Resolve was closed and opened again. Only a tunnel
 * that waits for Resolve is sure to change, and to wake the window, later.
 */
export function libraryMayChange(library: LibraryState | null, tunnel: TunnelState): boolean {
  if (!libraryOffered(tunnel) || library?.state === 'joined') {
    return false;
  }
  const resting = library?.state === 'resolve_closed' || library?.state === 'off';
  return !(resting && tunnel === 'waiting_for_resolve');
}

/**
 * What to ask next without the person. Resolve is not asked twice to open a
 * library it did not open: from then on Banc only looks.
 */
export function nextLibraryStep(library: LibraryState | null): LibraryStep {
  const failed =
    library?.state === 'not_selected' ||
    (library?.state === 'unverified' && library.reason === 'timed_out');
  return failed ? 'look' : 'when_idle';
}

/** Resolve gives the same silence while it starts: said only if it lasts. */
export const SILENCE_MS = 60_000;

/** Where a card copied into a project stands (`banc_agent::project::ingest`). */
export interface Ingest {
  state: 'copying' | 'interrupted' | 'stopped' | 'changed' | 'waiting' | 'safe' | 'freed';
  started_at: number;
  source: string;
  day: number;
  camera: string;
  folder: string;
  files: number;
  bytes: number;
  /** Not counting their proxies. The bytes too are absent from an older agent. */
  clips?: number;
  copied: number;
  copied_bytes?: number;
  published: number;
  at_depot: number;
  at_depot_bytes?: number;
  confirmed_at: number | null;
  stopped: { code: string; path: string; message: string } | null;
  changed: string[];
  changed_total: number;
  left_out: string[];
  left_out_total: number;
  /** No whole card: even `safe` does not allow to format. */
  loose?: boolean;
  /** Those that the camera made, among the files. */
  proxies?: { files: number; published: number; at_depot: number };
  /** Rushes copied here that a person sends later. */
  rushes_later?: boolean;
  held?: number;
  held_bytes?: number;
  /** Proxies whose original is not known: left as the camera put them. */
  unlinked?: string[];
  unlinked_total?: number;
}

/** What to copy. */
export interface Card {
  source: string;
  day: number;
  camera: string;
}

/** A card that is plugged in (`banc_agent::project::plugged`). */
export interface Plugged {
  source: string;
  name: string;
  /** This very card was copied here to its end. */
  copied: boolean;
}

/** A file that may be deleted here. It goes back to the agent as it came. */
export interface FreeFile {
  path: string;
  size: number;
}

/** What `project free --look` answers. */
export interface FreePlan {
  files: FreeFile[];
  kept: KeptFile[];
}

export interface Freed {
  files: number;
  bytes: number;
  kept: KeptFile[];
}

/** What Banc cannot know of a card, with what it would say. */
export interface CardQuestion {
  source: string;
  files: number;
  bytes: number;
  /** `false`: a camera that Banc does not know, or no card at all. */
  is_card: boolean;
  day: number;
  day_known: boolean;
  camera: string;
  camera_known: boolean;
}

export type DropKind = 'card' | 'rushes' | 'video' | 'sound' | 'image' | 'other';
export type DropGoes = 'rushes' | 'audio' | 'graphics' | 'media' | 'nowhere';

export interface DropChoice {
  goes: DropGoes;
  day: number;
  camera: string;
}

/** What a person dropped on a project, and what they decided of it. */
export interface DropWish {
  sources: string[];
  /** One per group of the plan. Empty: what Banc proposes. */
  choices: DropChoice[];
  /** Of the plan that was shown. */
  mark: string | null;
}

export interface DropGroup {
  kind: DropKind;
  name: string | null;
  source: string | null;
  files: number;
  bytes: number;
  names: string[];
  /** Why Banc thinks that these are rushes. */
  guess: 'format' | 'piece' | 'files' | 'folder' | null;
  /** The names of the folders say music, voices or effects. An older agent
   * never says it. */
  by_name?: boolean;
  day_from: 'name' | 'project' | 'dates' | 'nothing';
  camera_known: boolean;
  may_go: DropGoes[];
  choice: DropChoice;
  destination: Destination | null;
  folders: string[];
  folders_total: number;
  already: number;
  renamed: number;
  problems: { path: string; kind: 'bad_name' | 'twins' | 'taken' }[];
  problems_total: number;
  error: string | null;
}

export interface DropPlan {
  mark: string;
  groups: DropGroup[];
  left_out: { path: string; reason: string }[];
  left_out_total: number;
  files: number;
  bytes: number;
  needed: number;
  available: number;
  fits: boolean;
}

/** How a copy of dropped files ended. */
export interface Brought {
  cards: {
    group: number;
    name: string | null;
    ended: 'copied' | 'refused' | 'stopped';
    code: string | null;
  }[];
  assets: {
    copied: number;
    already: number;
    renamed: { wanted: string; path: string }[];
    failed: { path: string; code: string }[];
  };
  failed_total: number;
  renamed_total: number;
  publish_error: string | null;
  complete: boolean;
}

/** A copy that was cut, or that runs without this window. */
export interface Unfinished {
  at: number;
  running: boolean;
  sources: string[];
}

/** Where a card would go. `again`: it seems to be there already. */
export interface Destination {
  folder: string;
  again: boolean;
}

/** `refused`, `question` and `choose`: nothing was copied. The rest is in the
 * report of the card. */
export interface IngestAnswer {
  refused?: { path: string; kind: 'bad_name' | 'twins' | 'taken' }[];
  publish_error?: string | null;
  stopped?: boolean;
  folder?: string;
  question?: CardQuestion;
  /** Not only a card: a person looks at the plan. */
  choose?: boolean;
}

export type IngestProgress = { project: string } & (
  | { step: 'copy'; progress: SyncProgress & { percent: number } }
  | { step: 'publish'; progress: SyncProgress }
);

/** What the copy says as it goes: first where the card goes. */
export type IngestEvent =
  | IngestProgress
  | { project: string; step: 'destination'; progress: { folder: string; again: boolean } };

/** An exported project, numbered by the server. */
export interface Version {
  number: number;
  size: number;
  user: string;
  machine: string;
  published_at: number;
  comment: string;
}

/** What `banc-session versions` answers. */
export type VersionAnswer =
  | {
      state: 'listed';
      versions: Version[];
      more: boolean;
      /** Exported here and not published yet. */
      waiting: number;
      /** Opened here since its last version. */
      due: boolean;
    }
  | { state: 'published' | 'unchanged'; number: number }
  | { state: 'waiting'; reason: string }
  | { state: 'restored'; name: string }
  | { state: 'blocked'; reason: string; detail: string[] };

export type VersionOutcome = Exclude<VersionAnswer, { state: 'listed' }>;

/** How the version or its restoration ended, in words. */
export function versionOutcome(answer: VersionOutcome): Message {
  switch (answer.state) {
    case 'published':
    case 'unchanged':
      return { key: `versions.${answer.state}`, values: { number: answer.number } };
    case 'waiting':
      return { key: 'versions.kept' };
    case 'restored':
      return { key: 'versions.restored', values: { name: answer.name } };
    default: {
      const key = `versions.blocked.${answer.reason}`;
      return hasMessage(key)
        ? { key, values: { detail: answer.detail.join(', ') } }
        : openBlock(answer);
    }
  }
}

/** The files of the timeline shown in Resolve (`banc-session originals`). */
export type OriginalsAnswer =
  | {
      state: 'found';
      timeline: string;
      /** Titles and generators, which have no file. */
      generated: number;
      /** Compound and multicam clips that Banc cannot look into. */
      unopened: string[];
      plan: OriginalsPlan;
    }
  | { state: 'blocked'; reason: string; detail: string[] };

export interface OriginalsPlan {
  /** To fetch. */
  files: string[];
  bytes: number;
  here: number;
  /** Neither here nor published. */
  unpublished: string[];
  /** Not here, and retired from the project. */
  retired: string[];
  /** Outside the project's folder. */
  outside: string[];
  available: number;
  fits: boolean;
}

/** Why the files of the timeline are not known, in words. */
export function originalsBlock(answer: Extract<OriginalsAnswer, { state: 'blocked' }>): Message {
  // Those shared with the versions and the opening have the same words.
  const keys = [`originals.blocked.${answer.reason}`, `versions.blocked.${answer.reason}`];
  const key = keys.find(hasMessage);
  return key === undefined ? openBlock(answer) : { key };
}

/** What Banc will not fetch, and the names to show for each reason. */
export function originalsLeft(
  found: Extract<OriginalsAnswer, { state: 'found' }>,
): (Message & { names: string[] })[] {
  const { unopened, generated, plan } = found;
  const left = [
    { key: 'originals.unpublished' as const, n: plan.unpublished.length, names: plan.unpublished },
    { key: 'originals.retired' as const, n: plan.retired.length, names: plan.retired },
    { key: 'originals.outside' as const, n: plan.outside.length, names: plan.outside },
    { key: 'originals.unopened' as const, n: unopened.length, names: unopened },
    { key: 'originals.generated' as const, n: generated, names: [] },
  ];
  return left
    .filter((one) => one.n > 0)
    .map(({ key, n, names }) => ({ key, values: { n }, names }));
}

/** Where a file imported from elsewhere stands. */
export type ConsolidationStage =
  /** `reason` says what stopped the last try. */
  | { stage: 'waiting'; reason: string | null }
  /** Too large to be copied without asking. */
  | { stage: 'ask'; bytes: number }
  | { stage: 'refused'; bytes: number }
  /** In the project, but the clips still use the first file. */
  | { stage: 'copied'; target: string }
  | { stage: 'done'; target: string; at: number }
  | { stage: 'skipped'; reason: string };

export type ConsolidatedFile = { source: string; name: string; clips: number } & ConsolidationStage;

/** Clips that are only counted. `names` holds the first ones. */
export interface ClipListing {
  count: number;
  names: string[];
}

/** The files imported from elsewhere (`banc-session consolidation`). */
export type ConsolidationAnswer =
  | {
      state: 'listed';
      /** Clips of this workstation may point at the copies. */
      replace: boolean;
      /** No clip is replaced any more, since this one was not as before. */
      stopped: { why: 'undone' | 'not_undone' | 'unchecked'; project: string; clip: string } | null;
      files: ConsolidatedFile[];
      no_file: ClipListing;
      absent: ClipListing;
      error: string | null;
    }
  | { state: 'blocked'; reason: string; detail: string[] };

export interface ConsolidationGroup {
  key: MessageKey;
  n: number;
  names: string[];
}

/** What became of the files, one group per state and reason. Those that wait
 * for an answer, or were refused, are shown one by one instead. */
export function consolidationGroups(
  answer: Extract<ConsolidationAnswer, { state: 'listed' }>,
): ConsolidationGroup[] {
  const groups = new Map<MessageKey, string[]>();
  const add = (wanted: string, fallback: MessageKey, name: string) => {
    const key = hasMessage(wanted) ? wanted : fallback;
    groups.set(key, [...(groups.get(key) ?? []), name]);
  };
  for (const file of answer.files) {
    if (file.stage === 'done') {
      add('', 'consolidation.done', file.target);
    } else if (file.stage === 'copied') {
      add('', 'consolidation.copied', file.target);
    } else if (file.stage === 'waiting') {
      add(`consolidation.waiting.${file.reason}`, 'consolidation.waiting', file.name);
    } else if (file.stage === 'skipped') {
      add(`consolidation.skipped.${file.reason}`, 'consolidation.skipped', file.name);
    }
  }
  const found = [...groups].map(([key, names]) => ({ key, n: names.length, names }));
  const counted = [
    { key: 'consolidation.absent' as const, n: answer.absent.count, names: answer.absent.names },
    { key: 'consolidation.no_file' as const, n: answer.no_file.count, names: answer.no_file.names },
  ];
  return [...found, ...counted.filter((group) => group.n > 0)];
}

/** The rushes of a project in Resolve (`banc-session rushes`). */
export interface RushesState {
  state: 'known';
  /** Proxies are being made, by a program that does not need the window. */
  running: boolean;
  stopping: boolean;
  /** Files are being put in bins, by a program of its own too. */
  importing: boolean;
  /** Clips on their proxies get their originals. Absent: an older helper. */
  linking?: boolean;
  /** A person stopped one of the two. */
  paused: boolean;
  /** The last import. */
  import: RushesImport | null;
  /** The last proxies. */
  run: ProxyRun | null;
  /** Something of Banc is still in Resolve. */
  leftover: boolean;
  /** The render settings of a person were not given back. */
  lost: boolean;
}

export interface RushesImport {
  /** 0 when there never was one: only `elsewhere` and `end` count. */
  at: number;
  /** Files, while it runs. */
  total: number;
  done: number;
  /** Clips, then. */
  imported: number;
  already: number;
  refused: ClipListing;
  unread: ClipListing;
  /** Folders whose rushes are only on other machines. */
  elsewhere: string[];
  /** Absent: written by an older helper. */
  links?: OriginalLinks;
  end: { how: 'done' | 'stopped' } | { how: 'waiting'; reason: string; detail: string[] } | null;
}

/** The clips on their proxies, whose originals come later. */
export interface OriginalLinks {
  /** Clips, while it runs. */
  total: number;
  tried: number;
  linked: number;
  /** Originals that are not here. */
  waiting: number;
  /** By reason: the originals that are here, and stay out. */
  kept: Partial<Record<string, ClipListing>>;
  /** Graded on the picture of the proxy. */
  graded: ClipListing;
  /** A timeline was not as before: Banc links nothing else. */
  stopped: boolean;
}

export interface ProxyRun {
  started_at: number;
  total: number;
  done: number;
  linked: number;
  current: string | null;
  percent: number;
  failed: { name: string; reason: string }[];
  /** `null` without a program that runs: it was cut. */
  end:
    { how: 'done' | 'stopped' | 'stopped_in_resolve' } | { how: 'blocked'; reason: string } | null;
}

export interface ProxyPlan {
  state: 'plan';
  render: number;
  link: number;
  /** Of picture, not of render. */
  seconds: number;
  bytes: number;
  available: number;
  fits: boolean;
  skipped: ({ reason: string } & ClipListing)[];
}

export type RushesAnswer =
  RushesState | ProxyPlan | { state: 'blocked'; reason: string; detail: string[] };

export type RushesStep = 'import' | 'link' | 'plan' | 'render' | 'stop' | 'resume';

/** Why nothing goes on with the rushes, in words. */
export function rushesBlock(reason: string, detail: string[] = []): Message {
  const keys = ['rushes', 'versions'].map((area) => `${area}.blocked.${reason}`);
  const key = [...keys, `error.${reason}`].find(hasMessage);
  return key === undefined
    ? openBlock({ state: 'blocked', reason, detail })
    : { key, values: { detail: detail.join(', ') } };
}

/** How the last proxies ended. */
export function proxyEnd(run: ProxyRun): Message {
  const { end, done, total } = run;
  if (end?.how === 'blocked') {
    return rushesBlock(end.reason);
  }
  const values = { done, total };
  if (end?.how === 'done' && run.failed.length === 0) {
    return { key: 'rushes.end.done', values: { n: done + run.linked } };
  }
  return { key: `rushes.end.${end?.how === 'done' ? 'partly' : (end?.how ?? 'cut')}`, values };
}

/** The names of what failed, by reason. */
export function proxyFailures(run: ProxyRun): ConsolidationGroup[] {
  const groups = new Map<MessageKey, string[]>();
  for (const { name, reason } of run.failed) {
    const wanted = `rushes.failed.${reason}`;
    const key = hasMessage(wanted) ? wanted : 'rushes.failed';
    groups.set(key, [...(groups.get(key) ?? []), name]);
  }
  return [...groups].map(([key, names]) => ({ key, n: names.length, names }));
}

/** The clips that get no proxy, by reason. */
export function proxySkips(plan: ProxyPlan): ConsolidationGroup[] {
  return plan.skipped.map(({ reason, count, names }) => {
    const key = `rushes.skipped.${reason}`;
    return { key: hasMessage(key) ? key : 'rushes.skipped', n: count, names };
  });
}

/** A render of this workstation that the team does not have. */
export type Render = { name: string; folder: string; timeline: string } & (
  | { stage: 'unfinished' | 'unseen' | 'old' }
  /** `reason` says what stopped the last try. */
  | { stage: 'waiting'; reason: string | null }
  | { stage: 'skipped'; reason: string }
);

/** `banc-session renders`. */
export interface RenderList {
  renders: Render[];
  error: string | null;
}

export interface RenderGroup {
  key: MessageKey;
  renders: Render[];
}

/** One group per state and reason. */
export function renderGroups(renders: Render[]): RenderGroup[] {
  const groups = new Map<MessageKey, Render[]>();
  for (const render of renders) {
    const state: MessageKey = `renders.${render.stage}`;
    const wanted = 'reason' in render ? `${state}.${render.reason}` : state;
    const key = hasMessage(wanted) ? wanted : state;
    groups.set(key, [...(groups.get(key) ?? []), render]);
  }
  return [...groups].map(([key, renders]) => ({ key, renders }));
}

export interface Amount {
  files: number;
  bytes: number;
}

/** `banc-agent project hand-over`: before this computer is turned off. */
export interface HandOverReport {
  state:
    | 'ready'
    | 'unpublished'
    | 'cache_off'
    | 'cache_full'
    | 'cache_busy'
    | 'rendering'
    | 'interrupted';
  left: {
    cache: boolean;
    depot: boolean;
    for_depot: Amount;
    waiting: Amount;
    cached: Amount;
  };
  sent: Amount;
  unpublished: string[];
}

export interface HandOverNote {
  key: MessageKey;
  values: Record<string, string | number>;
}

/** Whether the computer can be turned off, then what is left, then why. */
export function handOverNotes({ state, left, unpublished }: HandOverReport): HandOverNote[] {
  const amount = ({ files, bytes }: Amount) => ({ files, size: fileSize(bytes) });
  const notes: HandOverNote[] = [];
  if (state === 'ready') {
    notes.push({ key: 'leave.ready', values: {} });
  } else {
    notes.push({ key: 'leave.not_ready', values: {} });
    if (left.waiting.files > 0) {
      notes.push({ key: 'leave.waiting', values: amount(left.waiting) });
    }
    const values = { projects: unpublished.join(', ') };
    notes.push({ key: `leave.reason.${state}`, values });
  }
  if (left.cached.files > 0) {
    notes.push({ key: 'leave.cached', values: amount(left.cached) });
  }
  if (left.for_depot.files > 0) {
    const key = left.depot ? 'leave.for_depot' : 'leave.for_absent_depot';
    notes.push({ key, values: amount(left.for_depot) });
  }
  return notes;
}

/** A render of the team's queue (`banc_proto::render::Job`). */
export interface RenderJob {
  id: number;
  order: {
    project: number;
    version: number;
    timeline: string;
    preset: string;
    not_before?: number | null;
    own_only?: boolean;
  };
  asked_by: number;
  user: string;
  machine: string;
  asked_at: number;
  state: 'waiting' | 'running' | 'done' | 'failed' | 'cancelled';
  renderer: { id: number; name: string } | null;
  failure: string | null;
  /** The first names of what a render lacks. */
  missing?: string[];
  ended_at: number | null;
}

/** Jobs of a full page: there may be older ones. */
export const JOBS_PAGE = 16;

export function isOpen(job: RenderJob): boolean {
  return job.state === 'waiting' || job.state === 'running';
}

/** Where a render of the queue stands, in words. */
export function jobState(job: RenderJob, now: number): Message {
  const after = job.order.not_before ?? 0;
  if (job.state === 'waiting') {
    return after > now
      ? { key: 'queue.state.later', values: { when: whenText(after, now) } }
      : { key: 'queue.state.waiting' };
  }
  if (job.state === 'failed') {
    const wanted = `queue.failed.${job.failure}`;
    const names = (job.missing ?? []).join(', ');
    // Without a name, a sentence that ends with one says nothing.
    const key = [names === '' ? `${wanted}.unnamed` : wanted, wanted].find(hasMessage);
    return { key: key ?? 'queue.failed', values: { names } };
  }
  return { key: `queue.state.${job.state}`, values: { machine: job.renderer?.name ?? '?' } };
}

/** Who can make a render, and what stops the others. */
export interface RenderMachines {
  chosen: number | null;
  machines: { id: number; name: string; user: string; obstacle: string | null }[];
}

/** What stops a machine, in words. */
export function machineState(
  machine: RenderMachines['machines'][number],
  chosen: number | null,
): MessageKey {
  if (machine.obstacle === null) {
    return machine.id === chosen ? 'queue.machine.chosen' : 'queue.machine.free';
  }
  const key = `queue.machine.${machine.obstacle}`;
  return hasMessage(key) ? key : 'queue.machine.unknown';
}

/** `banc-session ask-render`. */
export type RenderAnswer =
  | { state: 'choice'; timelines: string[]; current: string | null; presets: string[] }
  | { state: 'asked'; job: number; version: number }
  | { state: 'blocked'; reason: string; detail: string[] };

export interface RenderWish {
  timeline: string;
  preset: string;
  /** Unix seconds. `null`: as soon as a machine is free. */
  notBefore: number | null;
  ownOnly: boolean;
}

/** Why a render is not asked, in words. */
export function renderBlock(answer: Extract<RenderAnswer, { state: 'blocked' }>): Message {
  const areas = ['queue', 'versions'].map((area) => `${area}.blocked.${answer.reason}`);
  const key = areas.find(hasMessage);
  return key === undefined
    ? openBlock(answer)
    : { key, values: { detail: answer.detail.join(', ') } };
}

/** The files asked for that did not arrive. */
export function notReceived(files: string[], report: SyncReport): string[] {
  const asked = new Set(files);
  return report.issues.map((issue) => issue.path).filter((path) => asked.has(path));
}

/** Whether the state of a card may change without anyone here. */
export function isMoving(ingest: Ingest): boolean {
  return ingest.state === 'copying' || ingest.state === 'waiting';
}

/** What the server proposes to publish. */
export interface Proposal {
  manifest: Manifest;
  changed: boolean;
}

/** An archived project whose content can be deleted for good. */
export interface Erasable {
  /** Its `uid`. */
  project: string;
  name: string;
  title: string | null;
  archived_at: number;
  files: number;
  bytes: number;
  /** Contents that stay, because another project uses them. */
  shared: number;
}

export interface LinkSummary {
  server: string;
  fingerprint: string;
}

export interface KeyInfo {
  fingerprint: string;
}

export interface NewKey {
  fingerprint: string;
  recovery_code: string;
}

/** Error of a command: `code` maps to `error.<code>` in the catalogues. */
export class CommandError extends Error {
  readonly code: string;

  constructor(code: string, message: string) {
    super(message);
    this.code = code;
  }
}

type Invoke = <T>(command: string, args?: Record<string, unknown>) => Promise<T>;

/** Builds the client. `call` is replaced in tests. */
export function commands(call: Invoke = invoke) {
  async function run<T>(command: string, args?: Record<string, unknown>): Promise<T> {
    try {
      return await call<T>(command, args);
    } catch (error) {
      const failure = (error ?? {}) as { code?: string; message?: string };
      throw new CommandError(failure.code ?? 'unknown', failure.message ?? String(error));
    }
  }

  return {
    status: () => run<AgentStatus>('agent_status'),
    enrollWithLink: (link: string, name: string) => run<AgentStatus>('enroll', { link, name }),
    confirmManual: (id: string) => run<AgentStatus>('confirm_manual', { id }),
    checkUpdate: () => run<AgentStatus>('check_update'),
    installUpdate: () => run<AgentStatus>('install_update'),
    installResolve: () => run<AgentStatus>('install_resolve'),
    openResolveInstaller: () => run<void>('open_resolve_installer'),
    agentInstalled: () => run<boolean>('agent_installed'),
    reopen: () => run<void>('reopen'),
    appVersion: () => run<string>('app_version'),
    installAgent: () => run<void>('install_agent'),
    hostname: () => run<string>('hostname'),
    readLink: (link: string) => run<LinkSummary>('read_link', { link }),
    /** The invitation to use, kept until it is forgotten. */
    pendingLink: () => run<string | null>('pending_link'),
    /** Reads the clipboard: only for a click. */
    copiedInvitation: () => run<string | null>('copied_invitation'),
    /** A link, or the address of the server and the key. */
    keepInvitation: (first: string, key: string) => run<string>('keep_invitation', { first, key }),
    forgetInvitation: (joined: boolean) => run<void>('forget_invitation', { joined }),
    adminKeyStatus: () => run<KeyInfo | null>('admin_key_status'),
    adminKeyGenerate: () => run<NewKey>('admin_key_generate'),
    adminKeyConfirm: (lastGroup: string) => run<KeyInfo>('admin_key_confirm', { lastGroup }),
    adminKeyRestore: (code: string) => run<KeyInfo>('admin_key_restore', { code }),
    adminKeyRegister: (
      server: string,
      name: string,
      password: string,
      code: string,
      replace: boolean,
    ) => run<KeyInfo>('admin_key_register', { server, name, password, code, replace }),
    manifestPrepare: (server: string) => run<Proposal>('manifest_prepare', { server }),
    manifestPublish: () => run<number>('manifest_publish'),
    manifestCancel: () => run<void>('manifest_cancel'),
    pendingErase: () => run<boolean>('pending_erase'),
    pendingPublish: () => run<boolean>('pending_publish'),
    eraseList: (server: string) => run<Erasable[]>('erase_list', { server }),
    erasePrepare: (server: string, project: string) =>
      run<Erasable>('erase_prepare', { server, project }),
    eraseConfirm: (typed: string) => run<void>('erase_confirm', { typed }),
    eraseCancel: () => run<void>('erase_cancel'),
    projects: () => run<ProjectList>('project_list'),
    /** Puts the exports of `Export/` in the folder of the exports. */
    refileExports: (name: string) =>
      run<{ from: string; to: string }[]>('project_refile', { name }),
    projectPresence: () => run<People>('project_presence'),
    projectTemplates: () => run<ProjectTemplate[]>('project_templates'),
    createProject: (name: string, template: number | null) =>
      run<Project>('project_create', { name, template }),
    openProject: (name: string, closeProject: boolean, freed: FreedChoice | null = null) =>
      run<OpenResult>('project_open', { name, closeProject, freed }),
    /** What the project holds and what is here. Only looks. */
    media: (name: string) => run<Media>('project_media', { name }),
    /** Every clip of the project, with what it is found by. Only looks. */
    clips: (name: string) => run<Clip[]>('project_clips', { name }),
    /** A good take, and a few words. Not `sent`: they leave with the network. */
    noteClip: (name: string, path: string, good: boolean, text: string) =>
      run<{ sent: boolean }>('clip_note', { name, path, good, text }),
    /** The window of the system to print, or to make a PDF. */
    printReport: () => run<void>('report_print'),
    /** `false`: the person gave up. */
    saveReport: (name: string, text: string) => run<boolean>('report_save', { name, text }),
    showClip: (name: string, path: string) => run<void>('clip_show', { name, path }),
    /** Chooses what this workstation keeps, and follows it. */
    keepProject: (name: string, keep: Keep) => run<SyncReport>('project_keep', { name, keep }),
    volumeSpace: (names: string[]) => run<VolumeSpace | null>('volume_space', { names }),
    syncProject: (name: string) => run<SyncReport>('project_sync', { name }),
    handOver: () => run<HandOverReport>('project_hand_over'),
    originals: (name: string) => run<OriginalsAnswer>('project_originals', { name }),
    /** The comments of an export, for the open timeline. Only looks. */
    timelineReview: (name: string, choice: TimelineChoice) =>
      run<TimelineAnswer>('timeline_review', { name, ...choice }),
    addReview: (name: string, timeline: string, choice: TimelineChoice) =>
      run<TimelineAnswer>('timeline_review_add', { name, timeline, ...choice }),
    removeReview: (name: string, timeline: string) =>
      run<TimelineAnswer>('timeline_review_remove', { name, timeline }),
    consolidation: (name: string) => run<ConsolidationAnswer>('consolidation', { name }),
    answerConsolidation: (name: string, source: string, agreed: boolean) =>
      run<ConsolidationAnswer>('consolidation_answer', { name, source, agreed }),
    setReplacement: (name: string, replace: boolean) =>
      run<ConsolidationAnswer>('consolidation_replace', { name, replace }),
    resumeConsolidation: (name: string) =>
      run<ConsolidationAnswer>('consolidation_resume', { name }),
    renders: (name: string) => run<RenderList>('project_renders', { name }),
    renderChoice: (name: string) => run<RenderAnswer>('render_choice', { name }),
    askRender: (name: string, wish: RenderWish) =>
      run<RenderAnswer>('render_ask', { name, ...wish }),
    renderJobs: (before: number | null) => run<RenderJob[]>('render_jobs', { before }),
    renderMachines: (job: number) => run<RenderMachines>('render_machines', { job }),
    cancelRender: (job: number) => run<void>('render_cancel', { job }),
    renderConsent: (allow: boolean | null) => run<boolean>('render_consent', { allow }),
    rushes: (name: string, step?: RushesStep) =>
      run<RushesAnswer>('project_rushes', { name, step }),
    fetchFiles: (name: string, files: string[]) =>
      run<SyncReport>('project_fetch', { name, files }),
    versions: (name: string, before: number | null) =>
      run<VersionAnswer>('project_versions', { name, before }),
    publishVersion: (name: string, comment: string) =>
      run<VersionOutcome>('project_version_publish', { name, comment }),
    restoreVersion: (name: string, number: number) =>
      run<VersionOutcome>('project_version_restore', { name, number }),
    volumeDisks: () => run<DiskList>('volume_disks'),
    prepareVolume: (disk: string) => run<void>('volume_prepare', { disk }),
    projectFiles: (project: number, search: string, retired: boolean, before: number | null) =>
      run<FileSummary[]>('project_files', { project, search, retired, before }),
    fileHistory: (project: number, path: string, before: number | null) =>
      run<FileRevision[]>('project_history', { project, path, before }),
    retireFile: (project: number, path: string, revision: number, retired: boolean) =>
      run<void>('project_retire', { project, path, revision, retired }),
    restoreFile: (name: string, path: string, revision: number, base: number) =>
      run<{ path: string; revision: number }>('project_restore', {
        name,
        path,
        revision,
        base,
      }),
    chooseDropped: (folders: boolean) => run<string[]>('drop_choose', { folders }),
    planDrop: (project: string, wish: DropWish) => run<DropPlan>('drop_plan', { project, wish }),
    /** Without a wish, goes on with the copy that was cut. */
    copyDrop: (project: string, wish: DropWish | null) =>
      run<Brought>('drop_copy', { project, wish }),
    lookAtDrop: (project: string) => run<Unfinished | null>('drop_look', { project }),
    forgetDrop: (project: string) => run<Unfinished | null>('drop_forget', { project }),
    chooseSource: () => run<string | null>('ingest_choose'),
    chooseDrp: () => run<string | null>('existing_choose'),
    existingProject: (name: string, step: ExistingStep, closeProject = false) =>
      run<ExistingAnswer>('existing_project', { name, step, closeProject }),
    /** Banc works out the day and the camera. */
    shootCard: (project: string, source: string, rushesLater: boolean) =>
      run<IngestAnswer>('ingest_auto', { project, source, rushesLater }),
    copyCard: (project: string, card: Card, rushesLater: boolean) =>
      run<IngestAnswer>('ingest_copy', { project, ...card, rushesLater }),
    sendRushes: (project: string) => run<IngestAnswer>('ingest_send', { project }),
    moveCard: (project: string, folder: string, day: number, camera: string) =>
      run<IngestAnswer>('ingest_move', { project, folder, day, camera }),
    /** `seen`: someone is looking, and needs no notification. */
    checkCards: (project: string, seen: boolean) =>
      run<Ingest[]>('ingest_check', { project, seen }),
    /** The camera cards that are plugged in. */
    pluggedCards: (project: string) => run<Plugged[]>('ingest_cards', { project }),
    /** What could be deleted here. Only looks. */
    lookAtFree: (name: string) => run<FreePlan>('project_free_look', { name }),
    freeFiles: (name: string, files: FreeFile[]) => run<Freed>('project_free', { name, files }),
    resolveSettings: () => run<ResolveSettings>('resolve_settings'),
    confirmResolveSettings: () => run<ResolveSettings>('resolve_settings_confirm'),
    projectStates: (names: string[]) => run<Record<string, SyncState>>('project_states', { names }),
    library: (step: LibraryStep) => run<LibraryState>('library_step', { step }),
    libraryValues: () => run<LibraryValues>('library_values'),
  };
}

export type Commands = ReturnType<typeof commands>;

/** What to say while the service does not answer. */
export type Silence = 'missing' | 'updating' | 'waiting' | 'stopped';

/** A restart takes a few seconds, launchd waits ten before one. */
export const RESTART_MS = 45_000;
/** The updater gives a new version two minutes, then puts the old one back. */
export const UPDATE_MS = 5 * 60_000;

/**
 * Only a service that is not registered needs an installation. Otherwise it
 * is restarting, most often because of an update, and it comes back alone.
 */
export function silence(
  installed: boolean,
  lastPhase: UpdatePhase | undefined,
  elapsed: number,
): Silence {
  if (!installed) {
    return 'missing';
  }
  // The window looks every few seconds: it may have missed the last phase.
  const updating =
    lastPhase === 'downloading' ||
    lastPhase === 'waiting_for_resolve' ||
    lastPhase === 'installing';
  if (updating && elapsed < UPDATE_MS) {
    return 'updating';
  }
  return elapsed < RESTART_MS ? 'waiting' : 'stopped';
}

/** Whether version `a` comes before version `b`. */
export function isOlder(a: string, b: string): boolean {
  const parts = (version: string) => version.split('.').map(Number);
  const [left, right] = [parts(a), parts(b)];
  for (let index = 0; index < 3; index += 1) {
    const difference = (left[index] ?? 0) - (right[index] ?? 0);
    if (difference !== 0) {
      return difference < 0;
    }
  }
  return false;
}

/** Whether the page runs inside the Banc window rather than a browser. */
export function inWindow(scope: object = globalThis): boolean {
  return '__TAURI_INTERNALS__' in scope;
}
