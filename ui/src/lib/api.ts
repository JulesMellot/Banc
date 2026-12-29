// Client of the server's HTTP API (crates/banc-server/src/api.rs).
// The session cookie is HttpOnly: the browser sends it, this code never sees it.

import type { OlderResolve } from './agent';
import type { Agreement, ArchiveStanding } from './archive';
import { classOf, type Layout } from './folders';
import type { Way } from './link';

export type Os = 'macos' | 'windows' | 'linux';
export type MachineRole = 'workstation' | 'depot' | 'render';
export type PersonRole = 'admin' | 'editor' | 'colorist' | 'camera';
/** In the order of a choice. */
export const PERSON_ROLES: PersonRole[] = ['editor', 'colorist', 'camera', 'admin'];
export type InviteStatus = 'pending' | 'used' | 'expired' | 'revoked' | 'obsolete';

export interface Info {
  version: string;
  endpoint_id: string;
  relay_url: string | null;
  setup_required: boolean;
}

/** The build of the server that answers. */
export interface About {
  version: string;
  revision: string | null;
  built_at: number | null;
}

export interface Admin {
  id: number;
  name: string;
}

export interface SecondFactor {
  enabled: boolean;
  recovery_codes_left: number;
}

/** Shown once: the server does not give the secret again. */
export interface NewSecondFactor {
  secret: string;
  uri: string;
}

export interface RecoveryCodes {
  recovery_codes: string[];
}

/** Bytes received by the machines over a month, by each way. */
export interface Traffic {
  direct: number;
  relayed: number;
  cached: number;
}

/** `month`: 202612. `outbound`: what left the server. */
export interface TrafficMonth extends Traffic {
  month: number;
  outbound: number;
}

/** How contents stand. `copies`: held by 0, 1, 2, 3 or more machines that count today. */
export interface CopyCounts {
  files: number;
  originals: number;
  copies: [number, number, number, number];
  alone: number;
  alone_originals: number;
  /** Rushes that only a NAS has, on purpose. Not in `alone`. */
  offloaded: number;
  unsure: number;
  damaged: number;
  missing: number;
}

/** A file that is not safe, or `offloaded`. `path` null: `version` of the project. */
export interface ExposedFile {
  standing: 'unsure' | 'alone' | 'damaged' | 'missing' | 'offloaded';
  original: boolean;
  project: number;
  path: string | null;
  version: number | null;
  size: number;
  machines: number[];
}

/** The disk of a machine's files. `missing`: not plugged in. */
export interface Storage {
  missing: boolean;
  available: number;
  total: number;
}

export interface MachineSafety {
  id: number;
  silent: boolean;
  storage: Storage | null;
  low: boolean;
  alone: number;
  offloaded: number;
}

export interface Safety {
  total: CopyCounts;
  projects: ({ id: number; name: string } & CopyCounts)[];
  files: ExposedFile[];
  next: string | null;
  machines: MachineSafety[];
}

export interface Depot {
  id: number;
  name: string;
  connected: boolean;
  last_seen_at: number | null;
  agent_version: string;
  /** `null`: an older one does not tell. */
  storage: Storage | null;
  low: boolean;
  /** Not heard for too long: its copies do not count. */
  silent: boolean;
}

/** Where a file that a depot should hold stands there (`banc_server::depot::rules`). */
export type DepotState = 'held' | 'unsure' | 'coming' | 'waiting' | 'damaged' | 'missing';
export type DepotUse = 'original' | 'media' | 'export' | 'proxy' | 'version' | 'past';

/** `absent_bytes`: of those that are not there. */
export interface DepotExpected {
  files: number;
  coming: number;
  waiting: number;
  damaged: number;
  missing: number;
  unsure: number;
  absent_bytes: number;
}

export interface DepotProject extends DepotExpected {
  id: number;
  name: string;
  archived: boolean;
  bytes: Partial<Record<DepotUse, number>>;
}

export interface DepotSpace {
  projects: DepotProject[];
  expected: DepotExpected;
  /** Contents of several projects, in none of them. */
  shared: number;
  unused: number;
  backups: number;
  elsewhere: number | null;
  checks: { files: number; never: number; oldest: number | null };
}

export interface DepotTotals {
  files: number;
  bytes: number;
  absent: number;
  unsure: number;
  changed_at: number;
}

export type DepotFile = {
  kind: 'file';
  project: number;
  project_name: string;
  /** `null`: `version` of the project. */
  path: string | null;
  version: number | null;
  size: number;
  changed_at: number;
  state: DepotState;
};
export type DepotEntry =
  | ({ kind: 'folder'; name: string } & DepotTotals)
  | ({ kind: 'versions' } & DepotTotals)
  | DepotFile;

export interface ProjectName {
  id: number;
  name: string;
  archived: boolean;
}

export interface DepotPage {
  project: ProjectName | null;
  /** With the first page only. */
  totals: DepotTotals | null;
  entries: DepotEntry[];
  next: string | null;
}

export interface DepotHolder {
  id: number;
  name: string;
  role: MachineRole;
  connected: boolean;
  last_seen_at: number | null;
  counts: boolean;
}

export interface DepotDetail {
  project: ProjectName;
  path: string | null;
  version: number | null;
  comment: string | null;
  use: DepotUse;
  size: number;
  changed_at: number;
  user: string;
  machine: string;
  timeline: string | null;
  retired: boolean;
  state: DepotState;
  checked_at: number | null;
  damaged: boolean;
  /** As on the first page. `null`: no project uses it now. */
  standing: ExposedFile['standing'] | 'safe' | null;
  holders: DepotHolder[];
}

/** The files the server keeps until the depot has them. `quota` 0: none. */
export interface CacheSummary {
  quota: number;
  used: number;
  files: number;
  waiting: number;
  month: Traffic;
  outbound: number;
}

export interface AdminKey {
  public_key: string | null;
  fingerprint: string | null;
}

export interface DepotUpdates {
  target: string;
  depots: {
    machine: number;
    installed: string;
    managed: boolean;
    available: boolean;
    history: {
      id: number;
      requested_at: number;
      finished_at: number | null;
      target: string;
      phase:
        | 'queued'
        | 'downloading'
        | 'waiting'
        | 'restarting'
        | 'installed'
        | 'failed'
        | 'rolled_back';
    }[];
  }[];
}

export interface Machine {
  id: number;
  name: string;
  public_key: string;
  os: Os;
  arch: string;
  role: MachineRole;
  user_name: string;
  person_role: PersonRole;
  enrolled_at: number;
  last_seen_at: number | null;
  agent_version: string;
  /** Whether its Banc knows the projects with numbered folders. */
  numbered_folders?: boolean;
  os_version: string | null;
  hostname: string | null;
  resolve: { edition: 'studio' | 'free' | null; version: string } | null;
  revoked_at: number | null;
  online: boolean;
  /** How its connection travels, seen from the server. Absent: offline. */
  way?: Way;
  /** Someone else in the library has a newer Resolve. Absent: no one. */
  older_resolve?: OlderResolve;
}

export interface InviteRow {
  id: number;
  user_name: string;
  person_role: PersonRole;
  machine_role: MachineRole;
  created_at: number;
  expires_at: number;
  used_at: number | null;
  revoked_at: number | null;
  machine_id: number | null;
  status: InviteStatus;
}

export interface InviteCreated {
  invite: InviteRow;
  link: string;
  key: string;
  server: string;
  /** The page of the invitations does not answer: `link` only opens Banc.
   * Absent from an older server. */
  page_missing?: boolean;
}

export interface NewInvite {
  user_name: string;
  person_role: PersonRole;
  machine_role: MachineRole;
}

export type PackageKind =
  'copy' | 'pkg' | 'msi' | 'exe' | 'deb' | 'rpm' | 'run' | 'font' | 'manual';
export type Place = 'ofx' | 'lut' | 'fusion_templates' | 'scripts';
export type PackageState = 'installed' | 'pending' | 'failed' | 'manual' | 'unavailable';

/** What the detection rules say of a package that Banc did not install. */
export type Found = 'right' | 'other_version' | 'unreadable' | 'partial' | 'missing' | 'unknown';

/** How to recognise a package that someone else installed. */
export type DetectRule =
  | { type: 'file_exists'; path: string }
  | { type: 'bundle_version'; path: string; version: string }
  | { type: 'registry'; key: string; value: string; version: string }
  | { type: 'ofx_bundle'; name: string; version: string | null }
  | { type: 'font'; name: string };

export interface PackageFile {
  blake3: string;
  size: number;
  name: string;
}

export interface PackageBuild {
  os: Os;
  arch: string | null;
  kind: PackageKind;
  file: PackageFile | null;
  place: Place | null;
  args: string[];
  instructions: string | null;
  /** Absent when there is none. */
  detect?: DetectRule[];
}

export interface Package {
  id: string;
  version: string;
  required: boolean;
  builds: PackageBuild[];
}

export interface RequiredResolve {
  version: string;
  /** The installer of each system. Absent when there is none. */
  builds?: PackageBuild[];
  allow_downgrade?: boolean;
}

/** The version the team changes to at a date (`banc_proto::manifest::NextResolve`). */
export interface NextResolve {
  /** Unix seconds. */
  at: number;
  resolve: RequiredResolve;
}

export interface ManifestDraft {
  resolve: RequiredResolve | null;
  /** Left out when no change is planned. */
  resolve_next?: NextResolve;
  packages: Package[];
  /** Left out when nobody set any. */
  limits?: { consolidation_ask_above_gb?: number | null; free_archived?: boolean };
}

export interface Manifest extends ManifestDraft {
  version: number;
}

export interface ManifestView {
  published: { version: number; published_at: number; manifest: Manifest } | null;
  draft: ManifestDraft;
  changed: boolean;
  next_version: number;
}

export interface StoredFile {
  blake3: string;
  name: string;
  size: number;
  uploaded_at: number;
}

export interface PackageReport {
  id: string;
  version: string | null;
  state: PackageState;
  error: string | null;
  instructions: string | null;
  /** Absent from an older agent. */
  required?: boolean;
  /** Absent without rules, for what Banc installed, and from an older agent. */
  found?: Found;
}

export type InstallerPhase =
  | 'no_installer'
  | 'newer'
  | 'downloading'
  | 'ready'
  | 'waiting_for_resolve'
  | 'installing'
  | 'failed'
  | 'restart_needed'
  | 'unknown';

/** The way to the required Resolve (`banc_proto::packages::ResolveInstaller`). */
export interface ResolveInstaller {
  phase: InstallerPhase;
  fault?: string;
  number?: number;
  /** The verified installer can be opened by a person. */
  by_hand?: boolean;
  /** Only in the window. */
  percent?: number;
}

export interface WorkstationReport {
  manifest_version: number | null;
  refused: string | null;
  resolve_mismatch: boolean;
  resolve_required: string | null;
  /** Absent when the version fits, and from an older agent. */
  resolve_installer?: ResolveInstaller | null;
  /** Absent without a change of version, and from an older agent. */
  switchover?: Standing | null;
  packages: PackageReport[];
}

/** How far a change of version is (`banc_proto::switchover::Step`). */
export type SwitchoverStep =
  'planned' | 'closing' | 'backing_up' | 'open' | 'upgrading' | 'done' | 'cancelled' | 'unknown';

/** Where a workstation stands in it. */
export interface Standing {
  version: string;
  starts_at: number;
  step: SwitchoverStep;
  ready?: boolean;
  /** The workstation that upgrades the library, while this one waits. */
  waits_for?: string | null;
  clock_off?: boolean;
}

export type SwitchoverFailure =
  | 'no_admin_key'
  | 'no_depot'
  | 'depot_offline'
  | 'no_dump'
  | 'backup_failed'
  | 'refused'
  | 'timed_out';

export interface SwitchoverChange {
  version: string;
  from: string | null;
  at: number;
  starts_at: number;
  step: SwitchoverStep;
  failure: SwitchoverFailure | null;
  /** What keeps it from beginning, at this moment. */
  missing: SwitchoverFailure | null;
  closed_at: number | null;
  dump: string | null;
  opened_at: number | null;
  upgrader: string | null;
  turn_lost: boolean;
  upgraded_at: number | null;
  can_be_undone: boolean;
}

export interface SwitchoverMachine {
  id: number;
  name: string;
  user: string;
  connected: boolean;
  resolve: string | null;
  updated: boolean;
  ready: boolean;
  in_library: boolean;
}

export interface SwitchoverStatus {
  library: boolean;
  change: SwitchoverChange | null;
  machines: SwitchoverMachine[];
}

export type SwitchoverAction =
  { action: 'postpone'; to: number } | { action: 'cancel' | 'retry' | 'confirm' };

export interface MachinePackages {
  machine_id: number;
  reported_at: number;
  report: WorkstationReport;
}

export interface Project {
  id: number;
  uid: string;
  /** Also its folder. It never changes. */
  name: string;
  /** What to show instead, once an admin renamed the project. */
  title?: string;
  files: number;
  bytes: number;
  at_depot: number;
  /** Clips in Resolve that wait for their originals. Absent: none, or an older
   * server. */
  on_proxies?: number;
  created_at: number;
  /** Put away by an admin: read only. Older servers never say it. */
  archived_at?: number | null;
  /** Absent: the first names. */
  layout?: Layout;
  /** Its content was deleted for good. */
  erased?: boolean;
}

/** A project as the admin sees it. */
export interface AdminProject extends Project {
  /** Name of its project in Resolve, once someone opened it. */
  resolve: string | null;
  /** Depots that still have to delete its content. */
  erasing?: string[];
}

/** Files or revisions per page (`banc_proto::project::HISTORY_PAGE`). */
export const HISTORY_PAGE = 32;

/** A file of a project and its last revision. */
export interface FileSummary {
  path: string;
  size: number;
  revision: number;
  /** Empty if the workstation is forgotten. */
  user: string;
  machine: string;
  published_at: number;
  retired_at: number | null;
  change: number;
  /** The timeline it was rendered from. An older server does not know it. */
  timeline?: string | null;
  /** How many clips of it were on their proxies. Without it, nobody knows. */
  on_proxies?: number | null;
}

/** The class of a file follows from its folder. */
export const exportsOf = (files: FileSummary[], layout: Layout): FileSummary[] =>
  files.filter((file) => classOf(layout, file.path) === 'export');

export interface FileRevision {
  revision: number;
  size: number;
  user: string;
  machine: string;
  published_at: number;
  restored_from: number | null;
  /** Machines that hold this content, the depot included. */
  copies: number;
  at_depot: boolean;
}

/** The closed lists of `banc_proto::template`. */
export const frameRates = [
  '23.976',
  '24',
  '25',
  '29.97',
  '30',
  '47.952',
  '48',
  '50',
  '59.94',
  '60',
  '100',
  '119.88',
  '120',
] as const;
export const colorManagements = [
  'davinci_yrgb',
  'davinci_yrgb_color_managed',
  'aces_cct',
  'aces_cc',
] as const;
export const proxyFormats = [
  'dnxhr_lb',
  'dnxhr_sq',
  'dnxhr_hq',
  'dnxhr_hqx',
  'prores_proxy',
  'prores_lt',
  'prores_422',
  'prores_hq',
  'h264',
  'h265',
] as const;
export const screenSpaces = [
  'rec709_gamma24',
  'rec709_gamma22',
  'rec709_a',
  'srgb',
  'p3_d65',
  'rec2100_pq',
  'rec2100_hlg',
] as const;
export const workingSpaces = ['davinci_wide_gamut', ...screenSpaces] as const;
export const cameraSpaces = [
  'arri_logc3',
  'arri_logc4',
  'canon_log2',
  'canon_log3',
  'dji_dlog',
  'panasonic_vlog',
  'sony_slog3',
  'sony_slog3_cine',
] as const;
export const toneMappings = ['none', 'simple', 'luminance', 'davinci', 'saturation'] as const;
export const acesOutputs = ['rec709', 'p3_d65', 'rec2100_pq'] as const;
export const scalings = ['fit', 'fill', 'stretch', 'center'] as const;

/** What is left out stays as Resolve has it. */
export interface ColorDetails {
  input?: (typeof cameraSpaces)[number] | (typeof workingSpaces)[number];
  timeline?: (typeof workingSpaces)[number];
  output?: (typeof screenSpaces)[number];
  tone_mapping?: (typeof toneMappings)[number];
  aces_output?: (typeof acesOutputs)[number];
}

export interface TemplateSettings {
  width: number;
  height: number;
  frame_rate: (typeof frameRates)[number];
  color: (typeof colorManagements)[number];
  proxy: (typeof proxyFormats)[number];
  /** Older servers have none. */
  details?: ColorDetails;
  scaling?: (typeof scalings)[number];
}

export interface NewTemplate extends TemplateSettings {
  name: string;
}

export interface ProjectTemplate extends NewTemplate {
  id: number;
}

export const components = ['server', 'agent', 'session', 'window', 'updater'] as const;
export const levels = ['error', 'warn', 'info', 'debug'] as const;
type Component = (typeof components)[number];
type Level = (typeof levels)[number];

export interface DiagnosticFilter {
  machine_id?: number;
  component?: Component;
  level?: Level;
  before?: number;
}

export interface DiagnosticEvent {
  id: number;
  received_at: number;
  machine_id: number | null;
  component: Component;
  level: Level;
  code: string;
  build: number[];
  line: number;
  run: number;
  seq: number;
  at_ms: number;
  dropped: number;
  fault?: string;
  number?: number;
  elapsed_ms?: number;
  bytes?: number;
  relayed?: boolean;
  item?: number;
}

export interface Journal {
  format: number;
  generated_at: number;
  events: DiagnosticEvent[];
  more: boolean;
  storage: { files: number; bytes: number; at_depot: number; single_copy: number };
}

export function diagnosticsUrl(filter: DiagnosticFilter, download = false): string {
  const params = new URLSearchParams();
  if (filter.machine_id !== undefined) params.set('machine_id', String(filter.machine_id));
  if (filter.component) params.set('component', filter.component);
  if (filter.level) params.set('level', filter.level);
  if (download) params.set('export', 'true');
  else if (filter.before !== undefined) params.set('before', String(filter.before));
  const query = params.toString();
  return '/api/v1/admin/diagnostics' + (query ? '?' + query : '');
}

export const WEBHOOK_SERVICES = ['discord', 'slack', 'ntfy'] as const;
export type WebhookService = (typeof WEBHOOK_SERVICES)[number];

/** Where the server also sends the notifications. Never its whole address. */
export interface Webhook {
  language?: import('./language').Language;
  service: WebhookService;
  host: string;
  /** Whether the names of people, projects and files leave the server. */
  names: boolean;
  sent_at: number | null;
  failed_at: number | null;
  failure: string | null;
  waiting: number;
}

/** Without `url`, the address already kept for this service. */
export interface WebhookTarget {
  language?: import('./language').Language;
  service: WebhookService;
  url?: string;
}

/** The server's backups on the depots, and the check of the files they hold. */
export interface BackupStatus {
  alert: 'no_admin_key' | 'no_depot' | 'never' | 'late' | null;
  last_good: { made_at: number; library: BackupLibrary } | null;
  busy: boolean;
  failed_at: number | null;
  depots: { name: string; connected: boolean; refusal: BackupRefusal | null }[];
  keys: { fingerprint: string; current: boolean; last_made_at: number }[];
  checks: { files: number; never: number; oldest: number | null };
  damaged: DamagedFile[];
}

export type BackupLibrary =
  { state: 'off' } | { state: 'missing' } | { state: 'included'; made_at: number };

export type BackupRefusal = 'not_a_backup' | 'too_large' | 'too_many' | 'no_space' | 'unknown';

/** A copy that a depot found damaged. `elsewhere`: another machine has the file. */
export interface DamagedFile {
  found_at: number;
  depot: string;
  project: string | null;
  path: string | null;
  elsewhere: boolean;
}

/** An error answered by the server: `code` is stable, `message` is English. */
export class ApiError extends Error {
  readonly status: number;
  readonly code: string;

  constructor(status: number, code: string, message: string) {
    super(message);
    this.status = status;
    this.code = code;
  }
}

type Fetch = typeof fetch;

/** Sent at once: a proxy may cut a request that lasts more than a minute. */
export const PIECE = 4 * 1024 * 1024;
/** Attempts in a row without a piece received: about three minutes. */
const ATTEMPTS = 9;
const UPLOADS = '/api/v1/admin/packages/uploads';

interface UploadView {
  id: string;
  received: number;
  file: StoredFile | null;
}

/** Whether sending the same thing again a little later can work. */
function passes(error: unknown): boolean {
  if (!(error instanceof ApiError)) return false;
  return (
    ['upload_unknown', 'upload_elsewhere'].includes(error.code) ||
    [0, 408, 429].includes(error.status) ||
    (error.status >= 500 && error.status !== 507)
  );
}

const sleep = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));

/** What the server reads in an export before a link shows it. */
export interface ReviewMovie {
  video: string;
  sound: string | null;
  width: number;
  height: number;
  rate: [number, number];
  frames: number;
  start_frame: number | null;
  drop_frame: boolean;
}

/** A link to watch an export. */
export interface ReviewLink {
  id: number;
  title: string;
  private: boolean;
  created_at: number;
  expires_at: number;
  cut_at: number | null;
  watched_at: number | null;
  /** That time, straight from the NAS. */
  watched_direct: boolean;
  comments: number;
  /** From viewers, since the team last opened the page. */
  unseen: number;
  versions: { number: number; path: string; added_at: number }[];
}

/** Whether a video may go from the NAS to a browser without the server. */
export interface ReviewWay {
  allowed: boolean;
  /** `false`: the configuration of the server turns it off. */
  possible: boolean;
}

export interface NewReviewLink {
  project: number;
  path: string;
  title: string;
  days: number;
  password?: string;
}

/** Shown once: the server only keeps its hash. */
export interface ReviewAddress {
  id: number;
  address: string;
}

const REVIEWS = '/api/v1/admin/reviews';

/** Builds the client. `fetcher` is replaced in tests. */
export function client(
  fetcher: Fetch = (input, init) => fetch(input, init),
  pause: (ms: number) => Promise<void> = sleep,
) {
  async function request<T>(method: string, path: string, body?: unknown): Promise<T> {
    const init: RequestInit = { method, credentials: 'same-origin' };
    if (body !== undefined) {
      init.headers = { 'Content-Type': 'application/json' };
      init.body = JSON.stringify(body);
    }
    return send<T>(path, init);
  }

  async function send<T>(path: string, init: RequestInit): Promise<T> {
    let response: Response;
    try {
      response = await fetcher(path, init);
    } catch {
      throw new ApiError(0, 'network', 'server unreachable');
    }
    if (response.status === 204) {
      return undefined as T;
    }
    const data: unknown = await response.json().catch(() => null);
    if (!response.ok) {
      const error = (data ?? {}) as { error?: string; message?: string };
      throw new ApiError(
        response.status,
        error.error ?? 'unknown',
        error.message ?? response.statusText,
      );
    }
    return data as T;
  }

  /** In pieces. After a cut, asks the server where it stands and goes on. */
  async function uploadPackageFile(
    file: File,
    onProgress: (received: number) => void = () => undefined,
  ): Promise<StoredFile> {
    const { name, size, lastModified: modified } = file;
    for (let failures = 0; ;) {
      try {
        let view = await request<UploadView>('POST', UPLOADS, { name, size, modified });
        while (view.file === null) {
          onProgress(view.received);
          const query = new URLSearchParams({ offset: String(view.received), name });
          view = await send<UploadView>(`${UPLOADS}/${view.id}?${query}`, {
            method: 'PUT',
            credentials: 'same-origin',
            headers: { 'Content-Type': 'application/octet-stream' },
            body: file.slice(view.received, view.received + PIECE),
          });
          failures = 0;
        }
        return view.file;
      } catch (error) {
        failures += 1;
        if (!passes(error) || failures >= ATTEMPTS) throw error;
        await pause(Math.min(30, 2 ** failures) * 1000);
      }
    }
  }

  return {
    info: () => request<Info>('GET', '/api/v1/info'),
    setup: (token: string, name: string, password: string) =>
      request<Admin>('POST', '/api/v1/admin/setup', { token, name, password }),
    login: (name: string, password: string, code?: string) =>
      request<Admin>('POST', '/api/v1/admin/login', { name, password, code }),
    /** `code`: only when the second factor is on. */
    changePassword: (password: string, next: string, code?: string) =>
      request<void>('POST', '/api/v1/admin/password', { password, new_password: next, code }),
    secondFactor: () => request<SecondFactor>('GET', '/api/v1/admin/totp'),
    startSecondFactor: (password: string) =>
      request<NewSecondFactor>('POST', '/api/v1/admin/totp/start', { password }),
    enableSecondFactor: (code: string) =>
      request<RecoveryCodes>('POST', '/api/v1/admin/totp/enable', { code }),
    disableSecondFactor: (password: string, code: string) =>
      request<void>('POST', '/api/v1/admin/totp/disable', { password, code }),
    renewRecoveryCodes: (password: string, code: string) =>
      request<RecoveryCodes>('POST', '/api/v1/admin/totp/recovery-codes', { password, code }),
    logout: () => request<void>('POST', '/api/v1/admin/logout'),
    me: () => request<Admin>('GET', '/api/v1/admin/me'),
    about: () => request<About>('GET', '/api/v1/admin/server'),
    adminKey: () => request<AdminKey>('GET', '/api/v1/admin/admin-key'),
    interfaceError: (issue: { rejection: boolean; line: number; column: number }) =>
      request<void>('POST', '/api/v1/admin/diagnostics', issue),
    diagnostics: (filter: DiagnosticFilter) => request<Journal>('GET', diagnosticsUrl(filter)),
    machines: () => request<Machine[]>('GET', '/api/v1/admin/machines'),
    depotUpdates: () => request<DepotUpdates>('GET', '/api/v1/admin/depot-updates'),
    updateDepots: (machines: number[], target: string) =>
      request<void>('POST', '/api/v1/admin/depot-updates', { machines, target }),
    changePerson: (id: number, role: PersonRole) =>
      request<void>('POST', `/api/v1/admin/machines/${id}/person`, { person_role: role }),
    revokeMachine: (id: number) => request<void>('POST', `/api/v1/admin/machines/${id}/revoke`),
    cache: () => request<CacheSummary>('GET', '/api/v1/admin/cache'),
    safety: (after?: string) =>
      request<Safety>(
        'GET',
        `/api/v1/admin/safety${after ? `?after=${encodeURIComponent(after)}` : ''}`,
      ),
    traffic: () => request<TrafficMonth[]>('GET', '/api/v1/admin/traffic'),
    projects: () => request<AdminProject[]>('GET', '/api/v1/admin/projects'),
    forgetResolveProject: (id: number) =>
      request<void>('POST', `/api/v1/admin/projects/${id}/forget-resolve`),
    renameProject: (id: number, title: string) =>
      request<void>('PUT', `/api/v1/admin/projects/${id}/title`, { title }),
    archiveStanding: (id: number) =>
      request<ArchiveStanding>('GET', `/api/v1/admin/projects/${id}/archive`),
    archiveProject: (id: number, agreed: Agreement) =>
      request<void>('POST', `/api/v1/admin/projects/${id}/archive`, agreed),
    reopenProject: (id: number) => request<void>('POST', `/api/v1/admin/projects/${id}/reopen`),
    projectFiles: async (id: number, search: string, retired: boolean, before: number | null) => {
      const query = new URLSearchParams({ search, retired: String(retired) });
      if (before !== null) query.set('before', String(before));
      const path = `/api/v1/admin/projects/${id}/files?${query}`;
      return (await request<{ files: FileSummary[] }>('GET', path)).files;
    },
    fileHistory: async (id: number, file: string, before: number | null) => {
      const query = new URLSearchParams({ path: file });
      if (before !== null) query.set('before', String(before));
      const path = `/api/v1/admin/projects/${id}/history?${query}`;
      return (await request<{ revisions: FileRevision[] }>('GET', path)).revisions;
    },
    depots: () => request<Depot[]>('GET', '/api/v1/admin/depots'),
    depotSpace: (id: number) => request<DepotSpace>('GET', `/api/v1/admin/depots/${id}/space`),
    depotFiles: (id: number, query: URLSearchParams) =>
      request<DepotPage>('GET', `/api/v1/admin/depots/${id}/files?${query}`),
    depotFile: (id: number, query: URLSearchParams) =>
      request<DepotDetail>('GET', `/api/v1/admin/depots/${id}/file?${query}`),
    backups: () => request<BackupStatus>('GET', '/api/v1/admin/backups'),
    switchover: () => request<SwitchoverStatus>('GET', '/api/v1/admin/switchover'),
    changeSwitchover: (action: SwitchoverAction) =>
      request<SwitchoverStatus>('POST', '/api/v1/admin/switchover', action),
    backUp: () => request<BackupStatus>('POST', '/api/v1/admin/backups'),
    webhook: () => request<Webhook | null>('GET', '/api/v1/admin/webhook'),
    saveWebhook: (webhook: WebhookTarget & { names: boolean }) =>
      request<Webhook>('PUT', '/api/v1/admin/webhook', webhook),
    testWebhook: (target: WebhookTarget) =>
      request<void>('POST', '/api/v1/admin/webhook/test', target),
    turnWebhookOff: () => request<void>('DELETE', '/api/v1/admin/webhook'),
    templates: () => request<ProjectTemplate[]>('GET', '/api/v1/admin/templates'),
    saveTemplate: (template: NewTemplate) =>
      request<void>('POST', '/api/v1/admin/templates', template),
    deleteTemplate: (id: number) => request<void>('DELETE', `/api/v1/admin/templates/${id}`),
    invites: () => request<InviteRow[]>('GET', '/api/v1/admin/invites'),
    createInvite: (invite: NewInvite) =>
      request<InviteCreated>('POST', '/api/v1/admin/invites', invite),
    revokeInvite: (id: number) => request<void>('POST', `/api/v1/admin/invites/${id}/revoke`),
    packageFiles: () => request<StoredFile[]>('GET', '/api/v1/admin/packages/files'),
    uploadPackageFile,
    deletePackageFile: (blake3: string) =>
      request<void>('DELETE', `/api/v1/admin/packages/files/${blake3}`),
    packagesGrid: () => request<MachinePackages[]>('GET', '/api/v1/admin/packages/grid'),
    manifest: () => request<ManifestView>('GET', '/api/v1/admin/manifest'),
    saveManifestDraft: (draft: ManifestDraft) =>
      request<void>('PUT', '/api/v1/admin/manifest/draft', draft),
    reviews: (project: number) => request<ReviewLink[]>('GET', `${REVIEWS}?project=${project}`),
    lookAtExport: (project: number, path: string) =>
      request<ReviewMovie>('POST', `${REVIEWS}/look`, { project, path }),
    createReview: (link: NewReviewLink) => request<ReviewAddress>('POST', REVIEWS, link),
    addReviewVersion: (id: number, path: string) =>
      request<number>('POST', `${REVIEWS}/${id}/versions`, { path }),
    prolongReview: (id: number, days: number) =>
      request<void>('POST', `${REVIEWS}/${id}/prolong`, { days }),
    renewReview: (id: number, days: number) =>
      request<ReviewAddress>('POST', `${REVIEWS}/${id}/renew`, { days }),
    reviewWay: () => request<ReviewWay>('GET', `${REVIEWS}/direct`),
    setReviewWay: (allowed: boolean) => request<void>('POST', `${REVIEWS}/direct`, { allowed }),
    cutReview: (id: number) => request<void>('POST', `${REVIEWS}/${id}/cut`, {}),
  };
}

export type Api = ReturnType<typeof client>;

export const api = client();
