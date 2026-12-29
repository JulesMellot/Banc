<!-- "Ajouter un projet existant": a project begun without Banc, from its
     `.drp`. The file and a name, then what will be copied, then the end. -->
<script lang="ts">
  import { openBlock, type Commands } from '../lib/agent';
  import { nameFrom, percent, progressText } from '../lib/existing';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import DiskChoice from './DiskChoice.svelte';
  import type { Existing } from './existing.svelte';
  import ExistingEnd from './ExistingEnd.svelte';
  import ExistingPlan from './ExistingPlan.svelte';
  import type { Projects } from './projects.svelte';

  /** No project has it: the disk is asked for before the project exists. */
  const NO_PROJECT = 0;

  let {
    banc,
    projects,
    existing,
    onSee,
  }: {
    banc: Commands;
    projects: Projects;
    existing: Existing;
    onSee: (id: number) => void;
  } = $props();

  let file = $state('');
  let name = $state('');
  let error = $state('');

  const step = $derived(progressText(existing.progress));
  const bar = $derived(percent(existing.progress));
  /** Resolve stays on the project from the first look at its files. */
  const isLong = $derived(existing.plan !== null || existing.progress?.state === 'copying');
  const project = $derived(projects.list?.find((one) => one.name === existing.name));

  async function choose() {
    error = '';
    try {
      const chosen = await banc.chooseDrp();
      if (chosen !== null) {
        if (name.trim() === '' || name === nameFrom(file)) {
          name = nameFrom(chosen);
        }
        file = chosen;
      }
    } catch (e) {
      error = errorMessage(e);
    }
  }

  function start(event: SubmitEvent) {
    event.preventDefault();
    const wanted = { id: NO_PROJECT };
    void projects.withDisk(wanted, () => void existing.start(name.trim(), file));
  }
</script>

{#snippet trouble()}
  {#if existing.blocked}
    {const why = $derived(openBlock(existing.blocked))}
    <div class="note" role="alert">
      <p>{t(why.key, why.values)}</p>
      <div class="actions">
        {#if existing.blocked.reason === 'project_open'}
          <button onclick={() => existing.again(true)} disabled={projects.busy}>
            {t('open.close_project')}
          </button>
        {:else}
          <button onclick={() => existing.again(false)} disabled={projects.busy}>
            {t('common.retry')}
          </button>
        {/if}
      </div>
    </div>
  {/if}
  {#if existing.error}<p role="alert">{existing.error}</p>{/if}
{/snippet}

{#if existing.working}
  <div class="head">
    <div>
      <h1>{t('existing.title', { project: existing.name })}</h1>
    </div>
  </div>
  <div class="stack body">
    <p aria-live="polite">{t(step.key, step.values)}</p>
    {#if bar !== null}
      <progress max="100" value={bar} aria-label={t(step.key, step.values)}></progress>
    {/if}
    {#if isLong}<p class="muted">{t('existing.keep_open')}</p>{/if}
  </div>
{:else if existing.report}
  <ExistingEnd {existing} busy={projects.busy} onSee={project ? () => onSee(project.id) : null}>
    {@render trouble()}
  </ExistingEnd>
{:else if existing.plan}
  {#key existing.plan}
    <ExistingPlan {banc} {existing} plan={existing.plan} busy={projects.busy}>
      {@render trouble()}
    </ExistingPlan>
  {/key}
{:else}
  <div class="head">
    <div>
      <h1>{t('window.existing')}</h1>
      <p>{t('existing.hint')}</p>
    </div>
  </div>
  <form class="stack body" onsubmit={start}>
    <div class="file">
      <strong>{t('existing.file')}</strong>
      <div class="actions">
        <button type="button" onclick={choose}>{t('existing.choose')}</button>
        {#if file}<code>{file}</code>{/if}
      </div>
      <small>{t('existing.how')}</small>
    </div>
    <label>
      {t('projects.name')}
      <input bind:value={name} required maxlength="100" autocomplete="off" />
    </label>
    {#if error}<p role="alert">{error}</p>{/if}
    {#if projects.failure[NO_PROJECT]}
      <p role="alert">{projects.failure[NO_PROJECT]}</p>
    {/if}
    <div class="actions">
      <button
        type="submit"
        class="primary"
        disabled={projects.busy || file === '' || name.trim() === ''}
      >
        {t('existing.start')}
      </button>
      <span class="muted">{t('existing.start_hint')}</span>
    </div>
  </form>
  {#if projects.choice?.project === NO_PROJECT}
    <div class="note">
      <DiskChoice
        {banc}
        list={projects.choice.list}
        onReady={projects.onDisk}
        onCancel={() => (projects.choice = null)}
      />
    </div>
  {/if}
  <div class="troubles">{@render trouble()}</div>
{/if}

<style>
  .body {
    margin-top: 20px;
  }
  .file {
    display: grid;
    gap: 6px;
  }
  .file small {
    max-width: 65ch;
    color: var(--muted);
  }
  form.stack {
    gap: 18px;
  }
  label {
    width: 320px;
  }
  progress {
    width: 320px;
  }
  .note,
  .troubles {
    margin-top: 16px;
  }
</style>
