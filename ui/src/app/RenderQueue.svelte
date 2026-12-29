<!-- The renders asked by the team, and what this workstation does for others. -->
<script lang="ts">
  import { onMount } from 'svelte';

  import { isOpen, jobState, machineState } from '../lib/agent';
  import type { Commands, RenderJob, RenderMachines } from '../lib/agent';
  import type { Project } from '../lib/api';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import { whenText } from '../lib/when';
  import Help from './Help.svelte';
  import type { Renders } from './renders.svelte';

  /** Only while the list is shown. */
  const LOOK_EVERY_MS = 10_000;
  /** The question makes the machines say again whether they are free. */
  const MACHINES_AGAIN_MS = 5000;

  let {
    banc,
    renders,
    projects,
    me,
    admin,
    renderMachine,
  }: {
    banc: Commands;
    renders: Renders;
    projects: Project[];
    me: number;
    admin: boolean;
    renderMachine: boolean;
  } = $props();

  let asked = $state<{ job: number; found: RenderMachines | null } | null>(null);
  let working = $state(false);
  let again: ReturnType<typeof setTimeout> | undefined;

  async function cancel(job: RenderJob) {
    working = true;
    await renders.cancel(job);
    working = false;
  }

  async function why(job: RenderJob) {
    clearTimeout(again);
    asked = { job: job.id, found: null };
    try {
      await banc.renderMachines(job.id);
    } catch (e) {
      asked = null;
      renders.error = errorMessage(e);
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
    await renders.allow(box.checked);
    // What the service keeps, whatever was clicked.
    box.checked = renders.allowed === true;
    working = false;
  }

  function title(job: RenderJob): string {
    const number = job.order.project;
    const project = projects.find((one) => one.id === number);
    return project ? (project.title ?? project.name) : t('queue.project', { number });
  }

  const colors = { waiting: '', running: 'warn', done: 'ok', failed: 'bad', cancelled: 'muted' };

  onMount(() => {
    void renders.look();
    const timer = setInterval(() => {
      if (!working && document.visibilityState === 'visible') {
        void renders.look();
      }
    }, LOOK_EVERY_MS);
    return () => {
      clearInterval(timer);
      clearTimeout(again);
    };
  });
</script>

<div class="head">
  <div>
    <h1>{t('queue.title')}</h1>
    <p>{t('queue.intro')}</p>
  </div>
</div>

<div class="stack page">
  {#if renders.error}<p role="alert">{renders.error}</p>{/if}
  {#if renders.jobs === null}
    {#if !renders.error}<p class="muted">{t('common.loading')}</p>{/if}
  {:else if renders.jobs.length === 0}
    <p class="muted">{t('queue.none')}</p>
  {:else}
    <table>
      <tbody>
        {#each renders.jobs as job (job.id)}
          {const state = $derived(jobState(job, renders.now))}
          <tr>
            <td>
              <strong>
                {t('queue.job', { project: title(job), version: job.order.version })}
              </strong>
              <br />
              <small>
                {t('queue.job_detail', {
                  timeline: job.order.timeline,
                  preset: job.order.preset,
                })}
              </small>
            </td>
            <td class="muted" title={t('queue.by_title', { machine: job.machine })}>
              {t('queue.by', { user: job.user, when: whenText(job.asked_at, renders.now) })}
              {#if job.order.own_only}<br /><small>{t('queue.own')}</small>{/if}
            </td>
            <td>
              <span class={colors[job.state]}>{t(state.key, state.values)}</span>
              {#if isOpen(job)}
                <div class="actions">
                  {#if job.state === 'waiting'}
                    <button class="link" onclick={() => why(job)}>{t('queue.why')}</button>
                  {/if}
                  {#if admin || job.asked_by === me}
                    <button class="link" onclick={() => cancel(job)} disabled={working}>
                      {t('queue.cancel')}
                    </button>
                  {/if}
                </div>
              {/if}
            </td>
          </tr>
          {#if asked?.job === job.id && isOpen(job)}
            <tr>
              <td colspan="3" aria-live="polite">
                {#if asked.found === null}
                  <p class="muted">{t('queue.asking')}</p>
                {:else}
                  {const found = $derived(asked.found)}
                  {#if found.chosen === null}<p>{t('queue.nobody')}</p>{/if}
                  <ul class="plain">
                    {#each found.machines as machine (machine.id)}
                      <li>
                        {t('queue.machine_line', {
                          name: machine.name,
                          user: machine.user,
                          state: t(machineState(machine, found.chosen)),
                        })}
                      </li>
                    {/each}
                  </ul>
                {/if}
              </td>
            </tr>
          {/if}
        {/each}
      </tbody>
    </table>
    {#if renders.more}
      <button class="link" onclick={renders.older}>{t('queue.more')}</button>
    {/if}
  {/if}

  {#if renders.allowed !== null}
    <div class="stack consent">
      {#if renderMachine && !renders.allowed}
        <p class="warn">{t('queue.consent.render_machine')}</p>
      {/if}
      <label class="check">
        <input type="checkbox" checked={renders.allowed} onchange={allow} disabled={working} />
        <strong>{t('queue.consent')}</strong>
      </label>
      <p class="muted">{t('queue.consent.note')}</p>
      <Help question={t('queue.limits.title')}>
        <p>{t('queue.limits')}</p>
        <p>{t('queue.consent.stops')}</p>
      </Help>
    </div>
  {/if}
</div>

<style>
  .page {
    margin-top: 18px;
  }
  .consent {
    margin-top: 18px;
  }
  td {
    vertical-align: top;
  }
  td .actions {
    margin-top: 2px;
  }
</style>
