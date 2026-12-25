// The project begun without Banc that is being brought in. It outlives its
// screen: the copy may take hours, and the person looks elsewhere.
import type { Commands } from '../lib/agent';
import type {
  ExistingAnswer,
  ExistingPlan,
  ExistingProgress,
  ExistingReport,
  ExistingStage,
  ExistingStep,
} from '../lib/existing';
import { errorMessage } from '../lib/format';
import type { Projects } from './projects.svelte';

export class Existing {
  /** Of the project in Banc. */
  name = $state('');
  plan = $state<ExistingPlan | null>(null);
  report = $state<ExistingReport | null>(null);
  /** As the disk of the project remembers it. */
  stage = $state<ExistingStage | null>(null);
  blocked = $state<Extract<ExistingAnswer, { state: 'blocked' }> | null>(null);
  error = $state('');
  progress = $state<ExistingProgress | null>(null);
  working = $state(false);
  /** What stopped, to try it again. */
  private last: ExistingStep | null = null;

  private readonly banc: Commands;
  private readonly projects: Projects;

  constructor(banc: Commands, projects: Projects) {
    this.banc = banc;
    this.projects = projects;
  }

  /** The screen is asked for: for a new one, or to go on with `project`. */
  show = (project: string | null): void => {
    // What is in progress is shown, whatever was asked.
    if (this.working || (project === null && this.report === null)) {
      return;
    }
    if (project === null || project !== this.name || this.report !== null) {
      this.forget();
      this.name = project ?? '';
    }
    if (project !== null && this.plan === null) {
      void this.resume();
    }
  };

  forget = (): void => {
    this.name = '';
    this.plan = null;
    this.report = null;
    this.stage = null;
    this.blocked = null;
    this.error = '';
  };

  start = (name: string, file: string): Promise<void> => {
    this.name = name;
    return this.run({ step: 'start', file });
  };

  /** Shows what is left, or the plan if nobody agreed yet. */
  private resume = async (): Promise<void> => {
    await this.run({ step: 'status' });
    if (this.report === null && this.blocked === null && this.error === '') {
      const agreed = this.stage === 'copying' || this.stage === 'partial';
      await this.run(agreed ? { step: 'continue' } : { step: 'look', search: null });
    }
  };

  again = (closeProject: boolean): Promise<void> =>
    this.last === null ? Promise.resolve() : this.run(this.last, closeProject);

  run = async (step: ExistingStep, closeProject = false): Promise<void> => {
    this.last = step;
    this.working = true;
    this.progress = null;
    this.blocked = null;
    this.error = '';
    const quick = step.step === 'status' || step.step === 'done';
    if (!quick) {
      this.projects.setBusy('existing', null, true);
    }
    try {
      this.take(await this.banc.existingProject(this.name, step, closeProject));
    } catch (e) {
      this.error = errorMessage(e);
    }
    this.working = false;
    if (!quick) {
      this.projects.setBusy('existing', null, false);
      await this.projects.load();
    }
  };

  private take(answer: ExistingAnswer) {
    if (answer.state === 'plan') {
      this.plan = answer.plan;
      this.report = null;
    } else if (answer.state === 'finished') {
      this.report = answer.report;
      this.stage = null;
    } else if (answer.state === 'known') {
      this.report = answer.report;
      this.stage = answer.stage;
    } else {
      this.blocked = answer;
    }
  }
}
