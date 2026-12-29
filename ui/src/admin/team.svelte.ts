import {
  api,
  ApiError,
  type About,
  type AdminKey,
  type AdminProject,
  type BackupStatus,
  type CacheSummary,
  type InviteRow,
  type Machine,
  type MachinePackages,
  type ManifestDraft,
  type ManifestView,
  type ProjectTemplate,
  type Safety,
  type StoredFile,
  type TrafficMonth,
} from '../lib/api';
import { errorMessage, nowSeconds } from '../lib/format';
import { attention, verdict } from '../lib/overview';
import type { Route } from '../lib/routes';
import { Asking } from './question.svelte';

/** The server reads its whole catalog to count the copies: only for the pages
 * that show them, and not again before a while. */
const FRESH = 5 * 60;
const COPIES: Route['page'][] = [
  'home',
  'files',
  'projects',
  'archives',
  'project',
  'team',
  'machine',
];
/** The rest is a few short requests. */
const RECENT = 30;

/** What the server knows of the team, for every page. */
export class Team {
  about = $state<About | null>(null);
  adminKey = $state<AdminKey | null>(null);
  machines = $state<Machine[]>([]);
  projects = $state<AdminProject[]>([]);
  templates = $state<ProjectTemplate[]>([]);
  invites = $state<InviteRow[]>([]);
  manifest = $state<ManifestView | null>(null);
  files = $state<StoredFile[]>([]);
  grid = $state<MachinePackages[]>([]);
  backups = $state<BackupStatus | null>(null);
  cache = $state<CacheSummary | null>(null);
  traffic = $state<TrafficMonth[]>([]);
  /** `undefined`: on its way. `null`: the server could not say. */
  safety = $state<Safety | null | undefined>(undefined);

  now = $state(nowSeconds());
  loaded = $state(false);
  busy = $state(false);
  error = $state('');
  /** The page holds changes that nobody saved. */
  unsaved = $state(false);
  readonly asking = new Asking();

  readonly hasKey = $derived(Boolean(this.adminKey?.fingerprint));
  readonly items = $derived(
    attention(
      this.machines,
      this.grid,
      this.manifest,
      this.hasKey,
      this.backups,
      this.safety,
      this.about,
      this.projects.some((one) => one.layout === 'numbered' && one.archived_at == null),
    ),
  );
  readonly verdict = $derived(verdict(this.items));

  #countedAt = 0;
  /** Someone reads further than the first page of the files. */
  #further = false;
  #readAt = 0;
  /** What the last reading of the team left in `error`. */
  #readError = '';
  readonly #onSessionExpired: () => void;

  constructor(onSessionExpired: () => void) {
    this.#onSessionExpired = onSessionExpired;
  }

  /** Runs an action; a 401 sends back to the login form. */
  attempt = async (action: () => Promise<void>): Promise<boolean> => {
    this.error = '';
    try {
      await action();
      return true;
    } catch (e) {
      if (e instanceof ApiError && e.status === 401) {
        this.#onSessionExpired();
      } else {
        this.error = errorMessage(e);
      }
      return false;
    }
  };

  expired = () => this.#onSessionExpired();

  /** Runs an action, then reads everything again whatever happened. */
  async change(action: () => Promise<void>): Promise<boolean> {
    const done = await this.attempt(action);
    const error = this.error;
    await this.read();
    this.error ||= error;
    return done;
  }

  async read(): Promise<void> {
    this.busy = true;
    this.#readAt = nowSeconds();
    const read = await this.attempt(async () => {
      [
        this.about,
        this.adminKey,
        this.machines,
        this.projects,
        this.templates,
        this.invites,
        this.manifest,
        this.files,
        this.grid,
        this.backups,
        this.cache,
        this.traffic,
      ] = await Promise.all([
        api.about(),
        api.adminKey(),
        api.machines(),
        api.projects(),
        api.templates(),
        api.invites(),
        api.manifest(),
        api.packageFiles(),
        api.packagesGrid(),
        api.backups(),
        api.cache(),
        api.traffic(),
      ]);
      this.now = nowSeconds();
    });
    // Without a first answer there is nothing to show, not an empty team.
    this.loaded ||= read;
    this.#readError = this.error;
    this.busy = false;
  }

  async countCopies(): Promise<void> {
    this.#countedAt = nowSeconds();
    this.#further = false;
    try {
      this.safety = await api.safety();
    } catch (e) {
      this.safety = null;
      if (e instanceof ApiError && e.status === 401) {
        this.#onSessionExpired();
      }
    }
  }

  async moreFiles(): Promise<void> {
    const next = this.safety?.next;
    if (next) {
      await this.attempt(async () => {
        const page = await api.safety(next);
        // Another count may have started again from the first page meanwhile.
        if (this.safety?.next === next) {
          this.#further = true;
          this.safety = { ...page, files: [...this.safety.files, ...page.files] };
        }
      });
    }
  }

  /** Someone asks for the latest news. */
  async refresh(route: Route): Promise<void> {
    // Once at the first page, whichever it is: the menu counts what is to see.
    if (COPIES.includes(route.page) || this.#countedAt === 0) {
      void this.countCopies();
    }
    await this.read();
  }

  /** Someone arrives on a page, or comes back to it. */
  look(route: Route): void {
    if (document.visibilityState !== 'visible') {
      return;
    }
    const now = nowSeconds();
    const reading = this.#further && route.page === 'files';
    if (COPIES.includes(route.page) && !reading && now - this.#countedAt > FRESH) {
      void this.countCopies();
    }
    if (now - this.#readAt > RECENT && !this.busy) {
      void this.follow();
    }
  }

  /** Reads again without a person: what an action of theirs answered stays. */
  async follow(): Promise<void> {
    const answered = this.error === this.#readError ? '' : this.error;
    await this.read();
    this.error = answered || this.error;
  }

  /** Changes the draft that the server holds, not the copy of this page:
   * another tab may have saved meanwhile. */
  saveDraft(change: (draft: ManifestDraft) => ManifestDraft): Promise<boolean> {
    return this.attempt(async () => {
      const { draft } = await api.manifest();
      await api.saveManifestDraft(change(draft));
      [this.manifest, this.files] = await Promise.all([api.manifest(), api.packageFiles()]);
    });
  }
}
