// The renders asked by the team. Looked at when the window opens or comes
// back, and regularly only while the list is on the screen.
import { JOBS_PAGE, type Commands, type RenderJob } from '../lib/agent';
import { errorMessage, nowSeconds } from '../lib/format';

export class Renders {
  private readonly banc: Commands;
  jobs = $state<RenderJob[] | null>(null);
  more = $state(false);
  error = $state('');
  now = $state(nowSeconds());
  /** May this workstation render for the others? `null`: not known. */
  allowed = $state<boolean | null>(null);

  readonly running = $derived((this.jobs ?? []).filter((job) => job.state === 'running').length);
  readonly waiting = $derived((this.jobs ?? []).filter((job) => job.state === 'waiting').length);

  constructor(banc: Commands) {
    this.banc = banc;
  }

  start = async (): Promise<void> => {
    // An older service does not know.
    this.allowed = await this.banc.renderConsent(null).catch(() => null);
    await this.look();
  };

  look = async (): Promise<void> => {
    this.now = nowSeconds();
    try {
      const latest = await this.banc.renderJobs(null);
      const last = latest.at(-1)?.id ?? 0;
      const older = (this.jobs ?? []).filter((job) => job.id < last);
      if (older.length === 0) {
        this.more = latest.length === JOBS_PAGE;
      }
      this.jobs = [...latest, ...older];
      this.error = '';
    } catch (e) {
      this.error = errorMessage(e);
    }
  };

  older = async (): Promise<void> => {
    try {
      const page = await this.banc.renderJobs(this.jobs?.at(-1)?.id ?? null);
      this.jobs = [...(this.jobs ?? []), ...page];
      this.more = page.length === JOBS_PAGE;
    } catch (e) {
      this.error = errorMessage(e);
    }
  };

  cancel = async (job: RenderJob): Promise<void> => {
    let failed = '';
    await this.banc.cancelRender(job.id).catch((e: unknown) => (failed = errorMessage(e)));
    await this.look();
    if (failed !== '') {
      this.error = failed;
    }
  };

  allow = async (wanted: boolean): Promise<void> => {
    try {
      this.allowed = await this.banc.renderConsent(wanted);
    } catch (e) {
      this.error = errorMessage(e);
    }
  };
}
