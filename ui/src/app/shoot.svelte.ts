// The shoot of the day, for the workstation of a camera assistant: which
// project, and its cards. It lives as long as the window, so that a card that
// waits for its turn is copied whatever screen is shown.
import type { Commands, Ingest } from '../lib/agent';
import type { Project } from '../lib/api';
import { nowSeconds } from '../lib/format';
import { recall, remember } from '../lib/remember';
import { shootProject, type LastShoot } from '../lib/shoot';
import { ring } from './bell';
import { Clips } from './clips.svelte';
import { CardDesk } from './desk.svelte';
import type { Projects } from './projects.svelte';

/** The card that has just become safe moves once. */
const FRESH_MS = 1500;

export class Shoot {
  private readonly banc: Commands;
  private readonly projects: Projects;
  private readonly around: {
    shown: () => boolean;
    onSort: (project: Project, source: string) => void;
  };
  private last = $state(recall<LastShoot | null>('shoot', null));
  private readonly desks: Record<number, CardDesk> = {};
  private readonly lists: Record<number, Clips> = {};

  readonly project = $derived.by(() => shootProject(this.projects.active, this.last));
  fresh = $state<string[]>([]);

  constructor(banc: Commands, projects: Projects, around: Shoot['around']) {
    this.banc = banc;
    this.projects = projects;
    this.around = around;
  }

  choose = (project: number): void => {
    this.last = { project, at: nowSeconds() };
    remember('shoot', this.last);
  };

  deskOf(project: Project): CardDesk {
    const known = this.desks[project.id];
    if (known) {
      return known;
    }
    const desk = new CardDesk(this.banc, project.name, {
      shown: () => this.around.shown() && this.project?.id === project.id,
      withDisk: (then) => void this.projects.withDisk(project, then),
      onSort: (source) => this.around.onSort(project, source),
      onPublished: () => {
        this.choose(this.project?.id ?? project.id);
        void this.projects.load();
      },
      onSafe: (cards) => this.tell(cards),
    });
    this.desks[project.id] = desk;
    return desk;
  }

  /** The clips of the shoot, for the pages that show them. */
  clipsOf(project: Project): Clips {
    return (this.lists[project.id] ??= new Clips(this.banc, project.name));
  }

  private tell(cards: Ingest[]) {
    this.fresh = cards.map((card) => card.folder);
    setTimeout(() => (this.fresh = []), FRESH_MS);
    ring();
  }
}
