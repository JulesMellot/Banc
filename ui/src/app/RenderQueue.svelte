<script lang="ts">
  import { onMount } from 'svelte';

  import { isOpen, jobState, JOBS_PAGE, machineState } from '../lib/agent';
  import type { Commands, RenderJob, RenderMachines } from '../lib/agent';
  import type { Project } from '../lib/api';
  import { errorMessage, nowSeconds, relativeTime } from '../lib/format';
  import { t } from '../lib/i18n';

  /** Only while the list is shown. */
  const LOOK_EVERY_MS = 10_000;
  /** The question makes the machines say again whether they are free. */
  const MACHINES_AGAIN_MS = 5000;

  let {
    banc,
    me,
    admin,
    renderMachine,
  }: { banc: Commands; me: number; admin: boolean; renderMachine: boolean } = $props();

  let shown = $state(false);
  let jobs = $state<RenderJob[]>([]);
  let more = $state(false);
  let projects = $state<Project[]>([]);
  /** `null`: not known, with an older service. */
  let allowed = $state<boolean | null>(null);
  let asked = $state<{ job: number; found: RenderMachines | null } | null>(null);
  let working = $state(false);
  let error = $state('');
  let now = $state(nowSeconds());
  let again: ReturnType<typeof setTimeout> | undefined;

  const problem = (e: unknown) => (error = errorMessage(e));

  async function look() {
    now = nowSeconds();
    try {
      const latest = await banc.renderJobs(null);
      const last = latest.at(-1)?.id ?? 0;
      const older = jobs.filter((job) => job.id < last);
      if (older.length === 0) {
        more = latest.length === JOBS_PAGE;
      }
      jobs = [...latest, ...older];
      error = '';
    } catch (e) {
      problem(e);
    }
  }

  async function toggle() {
    shown = !shown;
    asked = null;
    if (shown) {
      jobs = [];
      projects = await banc.projects().catch(() => []);
      await look();
    }
  }

  async function older() {
    try {
      const page = await banc.renderJobs(jobs.at(-1)?.id ?? null);
      jobs = [...jobs, ...page];
      more = page.length === JOBS_PAGE;
    } catch (e) {
      problem(e);
    }
  }

  async function cancel(job: RenderJob) {
    working = true;
    let failed: unknown = null;
    await banc.cancelRender(job.id).catch((e: unknown) => (failed = e));
    await look();
    if (failed !== null) {
      problem(failed);
    }
    working = false;
  }

  async function why(job: RenderJob) {
    clearTimeout(again);
    asked = { job: job.id, found: null };
    try {
      await banc.renderMachines(job.id);
    } catch (e) {
      asked = null;
      problem(e);
      return;
    }
    again = setTimeout(async () => {
      const found = await banc.renderMachines(job.id).catch(() => null);
      if (asked?.job === job.id) {
        asked = found === null ? null : { job: job.id, found };
      }
    }, MACHINES_AGAIN_MS);
  }

  async function allow(event: Event & { currentTarget: HTMLInputElement }) {
    const box = event.currentTarget;
    working = true;
    try {
      allowed = await banc.renderConsent(box.checked);
    } catch (e) {
      problem(e);
    }
    // What the service keeps, whatever was clicked.
    box.checked = allowed === true;
    working = false;
  }

  function title(job: RenderJob): string {
    const number = job.order.project;
    const project = projects.find((one) => one.id === number);
    return project ? (project.title ?? project.name) : t('queue.project', { number });
  }

  onMount(() => {
    void banc
      .renderConsent(null)
      .then((value) => (allowed = value))
      .catch(() => {});
    const timer = setInterval(() => {
      if (shown && !working) {
        void look();
      }
    }, LOOK_EVERY_MS);
    return () => {
      clearInterval(timer);
      clearTimeout(again);
    };
  });
</script>

<section>
  <h2>{t('queue.title')}</h2>
  {#if allowed !== null}
    {#if renderMachine && !allowed}<p role="alert">{t('queue.consent.render_machine')}</p>{/if}
    <label class="consent">
      <input type="checkbox" checked={allowed} onchange={allow} disabled={working} />
      {t('queue.consent')}
    </label>
    <p><small>{t('queue.consent.note')}</small></p>
    <p><small>{t('queue.limits')}</small></p>
  {/if}
  {#if error}<p role="alert">{error}</p>{/if}
  <button class="ghost" onclick={toggle} aria-expanded={shown}>{t('queue.title')}</button>
  {#if shown}
    <p><small>{t('queue.intro')}</small></p>
    {#if jobs.length === 0 && !error}<p>{t('queue.none')}</p>{/if}
    <ul>
      {#each jobs as job (job.id)}
        {@const state = jobState(job, now)}
        <li>
          {t('queue.job', {
            project: title(job),
            version: job.order.version,
            timeline: job.order.timeline,
            preset: job.order.preset,
          })}
          <p>{t(state.key, state.values)}</p>
          <small>
            {t('queue.by', {
              user: job.user,
              machine: job.machine,
              when: relativeTime(job.asked_at, now),
            })}
            {#if job.order.own_only}{t('queue.own')}{/if}
          </small>
          {#if isOpen(job)}
            <div>
              {#if job.state === 'waiting'}
                <button class="ghost" onclick={() => why(job)}>{t('queue.why')}</button>
              {/if}
              {#if admin || job.asked_by === me}
                <button class="ghost" onclick={() => cancel(job)} disabled={working}>
                  {t('queue.cancel')}
                </button>
              {/if}
            </div>
          {/if}
          {#if asked?.job === job.id && isOpen(job)}
            {#if asked.found === null}
              <p aria-live="polite">{t('queue.asking')}</p>
            {:else}
              {@const found = asked.found}
              {#if found.chosen === null}<p>{t('queue.nobody')}</p>{/if}
              <ul>
                {#each found.machines as machine (machine.id)}
                  <li>
                    <strong>{machine.name}</strong>
                    ({machine.user})&nbsp;: {t(machineState(machine, found.chosen))}
                  </li>
                {/each}
              </ul>
            {/if}
          {/if}
        </li>
      {/each}
    </ul>
    {#if more}<button class="ghost" onclick={older}>{t('queue.more')}</button>{/if}
  {/if}
</section>

<style>
  ul {
    list-style: none;
    padding: 0;
  }
  li {
    padding: 0.4rem 0;
    overflow-wrap: anywhere;
  }
  li li {
    padding: 0.1rem 0 0.1rem 1rem;
  }
  p {
    margin: 0.4rem 0;
    overflow-wrap: anywhere;
  }
  .consent {
    display: flex;
    gap: 0.5rem;
  }
</style>
