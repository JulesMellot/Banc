// The projects of the team, for every screen of the window: the list, where
// each one stands here, and the work in progress.
import {
  asksForDisk,
  type Behind,
  type Commands,
  type ConsolidationAnswer,
  type DiskList,
  type FreedChoice,
  type OpenProgress,
  type OpenResult,
  type OlderResolve,
  type People,
  type Presence,
  type FolderProgress,
  type SyncState,
  type VolumeSpace,
  type VolumeState,
} from '../lib/agent';
import type { Project } from '../lib/api';
import { errorMessage, nowSeconds } from '../lib/format';
import type { Keep } from '../lib/keep';
import type { Media } from '../lib/project';
import { onlyDisk } from '../lib/todo';

/** What the person started and has to wait for. One thing at a time. */
type Work = 'sync' | 'keep' | 'open' | 'disk' | 'leave' | 'existing';

export class Projects {
  readonly banc: Commands;

  list = $state<Project[] | null>(null);
  /** The workstations that do not see the projects with numbered folders. */
  behind = $state<Behind[]>([]);
  error = $state('');
  states = $state<Record<string, SyncState>>({});
  present = $state<Presence[]>([]);
  older = $state<OlderResolve[]>([]);
  space = $state<VolumeSpace | null>(null);
  media = $state<Record<number, Media>>({});
  mediaError = $state<Record<number, string>>({});
  /** The files imported from elsewhere, by project. */
  imports = $state<Record<number, ConsolidationAnswer>>({});
  now = $state(nowSeconds());

  volume = $state<VolumeState>('unknown');
  /** Changes when Resolve's settings may have something new to say. */
  synced = $state(0);

  /** What goes on, and in which project. */
  working = $state<{ what: Work; project: number | null } | null>(null);
  progress = $state<FolderProgress | null>(null);
  opening = $state<OpenProgress | null>(null);
  /** How the last opening ended, by project. */
  opened = $state<Record<number, OpenResult>>({});
  /** What went wrong at the last click, by project. */
  failure = $state<Record<number, string>>({});
  /** The question about the disk, and what waits for its answer. */
  choice = $state<{ project: number; list: DiskList; then: () => void } | null>(null);
  /** The disks, once asked for a workstation without a volume. */
  disks = $state<DiskList | null>(null);
  /** What was said about the freed files, for the questions that follow. */
  freedChoice = $state<FreedChoice | null>(null);
  /** The state in `volume` comes every few seconds. */
  private chosen = false;

  readonly busy = $derived(this.working !== null || this.choice !== null);
  /** Nothing is made in an archived project any more: it is shown apart. */
  readonly active = $derived((this.list ?? []).filter((project) => project.archived_at == null));
  readonly archived = $derived((this.list ?? []).filter((project) => project.archived_at != null));

  constructor(banc: Commands) {
    this.banc = banc;
  }

  private get names(): string[] {
    return (this.list ?? []).map((project) => project.name);
  }

  isDoing(what: Work, project: Project): boolean {
    return this.working?.what === what && this.working.project === project.id;
  }

  isHere(project: Project): boolean {
    return this.states[project.name] !== undefined;
  }

  load = async (): Promise<void> => {
    try {
      const { projects, behind } = await this.banc.projects();
      this.list = projects;
      this.behind = behind;
      this.error = '';
    } catch (e) {
      this.error = errorMessage(e);
    }
    await Promise.all([this.look(), this.lookForPeople(), this.measure()]);
  };

  /** Only when the window opens and after some work: nothing at rest. */
  private async measure() {
    this.space = await this.banc.volumeSpace(this.names).catch(() => null);
  }

  lookForPeople = async (): Promise<void> => {
    // An older server does not know.
    const nobody: People = { present: [], older: [] };
    const people = await this.banc.projectPresence().catch(() => nobody);
    this.present = people.present;
    this.older = people.older;
  };

  look = async (): Promise<void> => {
    this.now = nowSeconds();
    try {
      this.states = await this.banc.projectStates(this.names);
    } catch {
      // Shown as they were. The next look comes soon.
    }
  };

  /** What this project holds, and what is here. */
  lookAtMedia = async (project: Project): Promise<void> => {
    try {
      this.media[project.id] = await this.banc.media(project.name);
      delete this.mediaError[project.id];
    } catch (e) {
      this.mediaError[project.id] = errorMessage(e);
    }
  };

  /** Starts a small program: for the project on the screen or in Resolve. */
  lookAtImports = async (project: Project): Promise<void> => {
    try {
      this.imports[project.id] = await this.banc.consolidation(project.name);
    } catch {
      // Shown as it was. Its own page says why.
    }
  };

  /** The first files on this workstation need a disk: asked once, here. */
  withDisk = async (project: Pick<Project, 'id'>, then: () => void): Promise<void> => {
    if (this.volume !== 'absent' || this.chosen) {
      then();
      return;
    }
    this.working = { what: 'disk', project: project.id };
    delete this.failure[project.id];
    let failed = false;
    try {
      const list = await this.banc.volumeDisks();
      if (asksForDisk(list)) {
        this.choice = { project: project.id, list, then };
      }
    } catch (e) {
      failed = true;
      this.failure[project.id] = errorMessage(e);
    }
    this.working = null;
    if (this.choice === null && !failed) {
      then();
    }
  };

  onDisk = (): void => {
    const then = this.choice?.then;
    this.chosen = true;
    this.choice = null;
    then?.();
  };

  /**
   * Prepares the disk before any project, so that Resolve can be set up at
   * once. Alone when there is one disk. If it fails, the first project tries
   * again and says why.
   */
  settleDisk = async (): Promise<void> => {
    try {
      const list = await this.banc.volumeDisks();
      const only = onlyDisk(list);
      if (only !== null) {
        await this.banc.prepareVolume(only);
        this.onSettled();
      } else {
        this.disks = list;
      }
    } catch {
      // The logs have it.
    }
  };

  /** The volume was created before any project. */
  onSettled = (): void => {
    this.chosen = true;
    this.disks = null;
    this.synced += 1;
    void this.measure();
  };

  sync = (project: Project): Promise<void> =>
    this.move('sync', project, () => this.banc.syncProject(project.name));

  /** Chooses what stays here, then deletes or fetches what that takes. */
  keep = (project: Project, keep: Keep): Promise<void> =>
    this.move('keep', project, () => this.banc.keepProject(project.name, keep));

  /** Back to a project that this workstation had put away. */
  comeBack = async (project: Project, keep: Keep): Promise<void> => {
    delete this.opened[project.id];
    await this.keep(project, keep);
    if (this.failure[project.id] === undefined) {
      await this.open(project, false);
    }
  };

  private move = async (
    what: 'sync' | 'keep',
    project: Project,
    work: () => Promise<unknown>,
  ): Promise<void> => {
    this.start(what, project);
    try {
      await work();
    } catch (e) {
      this.failure[project.id] = errorMessage(e);
    }
    await this.load();
    this.working = null;
    this.synced += 1;
  };

  /** The files of a timeline. A failure is shown beside them. */
  fetchFiles = async (project: Project, files: string[]) => {
    this.start('sync', project);
    try {
      return await this.banc.fetchFiles(project.name, files);
    } finally {
      await this.look();
      this.working = null;
      this.synced += 1;
    }
  };

  open = async (
    project: Project,
    closeProject: boolean,
    freed: FreedChoice | null = null,
  ): Promise<void> => {
    this.start('open', project);
    this.freedChoice = freed;
    this.opening = null;
    this.opened = {};
    try {
      this.opened[project.id] = await this.banc.openProject(project.name, closeProject, freed);
    } catch (e) {
      this.failure[project.id] = errorMessage(e);
    }
    this.working = null;
    await Promise.all([this.look(), this.lookForPeople()]);
    this.synced += 1;
  };

  /** Files are sent before a shutdown, or those of a project begun without
   * Banc are looked at. */
  setBusy = (what: 'leave' | 'existing', project: Project | null, busy: boolean): void => {
    this.progress = null;
    this.working = busy ? { what, project: project?.id ?? null } : null;
  };

  private start(what: Work, project: Project) {
    this.working = { what, project: project.id };
    this.progress = null;
    delete this.failure[project.id];
  }
}
