<!-- A new project for the team. Also the first screen of a team without any. -->
<script lang="ts">
  import { onMount } from 'svelte';

  import { behindText, type Commands } from '../lib/agent';
  import type { ProjectTemplate } from '../lib/api';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import type { Projects } from './projects.svelte';

  let {
    banc,
    projects,
    connected,
    onCreated,
  }: {
    banc: Commands;
    projects: Projects;
    connected: boolean;
    onCreated: (id: number) => void;
  } = $props();

  let name = $state('');
  let templates = $state<ProjectTemplate[]>([]);
  let template = $state<number | null>(null);
  let creating = $state(false);
  let error = $state('');

  const late = $derived(behindText(projects.behind, 'new'));
  const first = $derived(projects.list !== null && projects.active.length === 0);

  onMount(async () => {
    // An older server has none.
    templates = await banc.projectTemplates().catch(() => []);
    template = templates[0]?.id ?? null;
  });

  async function create(event: SubmitEvent) {
    event.preventDefault();
    creating = true;
    error = '';
    try {
      const project = await banc.createProject(name.trim(), template);
      name = '';
      await projects.load();
      onCreated(project.id);
    } catch (e) {
      error = errorMessage(e);
    }
    creating = false;
  }
</script>

{#if projects.list === null}
  {#if projects.error === ''}
    <p class="muted">{t(connected ? 'common.loading' : 'connection.connecting')}</p>
  {/if}
{:else}
  <div class="head">
    <div>
      <h1>{t(first ? 'projects.first' : 'window.new')}</h1>
      <p>{t('projects.new_hint')}</p>
    </div>
  </div>
  <form onsubmit={create}>
    <label>
      {t('projects.name')}
      <input bind:value={name} required maxlength="100" autocomplete="off" />
    </label>
    {#if templates.length > 0}
      <label>
        {t('projects.template')}
        <select bind:value={template}>
          {#each templates as one (one.id)}
            <option value={one.id}>{one.name}</option>
          {/each}
        </select>
      </label>
    {/if}
    {#if late}<p class="warn">{t(late.key, late.values)}</p>{/if}
    {#if error}<p role="alert">{error}</p>{/if}
    <div>
      <button
        type="submit"
        class="primary"
        disabled={creating || name.trim() === ''}
        aria-busy={creating}
      >
        {creating ? t('projects.creating') : t('projects.create')}
      </button>
    </div>
  </form>
{/if}

<style>
  form {
    margin-top: 20px;
    max-width: 320px;
  }
</style>
