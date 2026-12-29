<!-- The files imported from elsewhere. The questions and the stops are shown on
     top of the project, the rest among its files. -->
<script lang="ts">
  import { onMount } from 'svelte';

  import { consolidationGroups, originalsBlock } from '../lib/agent';
  import type { Commands, ConsolidationAnswer } from '../lib/agent';
  import type { Project } from '../lib/api';
  import { errorMessage, reasonText } from '../lib/format';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import Listing from './Listing.svelte';
  import type { Projects } from './projects.svelte';

  let {
    banc,
    projects,
    project,
    part,
  }: { banc: Commands; projects: Projects; project: Project; part: 'questions' | 'rest' } =
    $props();

  let working = $state(false);
  let error = $state('');

  const answer = $derived(projects.imports[project.id] ?? null);
  const listed = $derived(answer?.state === 'listed' ? answer : null);
  const block = $derived(answer?.state === 'blocked' ? originalsBlock(answer) : null);
  const asked = $derived((listed?.files ?? []).filter((file) => file.stage === 'ask'));
  const refused = $derived((listed?.files ?? []).filter((file) => file.stage === 'refused'));
  const groups = $derived(listed === null ? [] : consolidationGroups(listed));

  async function work(does: () => Promise<ConsolidationAnswer>) {
    working = true;
    error = '';
    try {
      projects.imports[project.id] = await does();
    } catch (e) {
      error = errorMessage(e);
    }
    working = false;
  }

  const decide = (source: string, agreed: boolean) =>
    work(() => banc.answerConsolidation(project.name, source, agreed));

  onMount(() => {
    if (part === 'questions') {
      void projects.lookAtImports(project);
    } else {
      void work(() => banc.consolidation(project.name));
    }
  });
</script>

{#if part === 'questions'}
  {#if listed?.stopped}
    {const { why, clip, project: where } = $derived(listed.stopped)}
    <div class="note apart">
      <p role="alert">{t(`consolidation.stopped.${why}`, { clip, project: where })}</p>
      <div class="actions">
        <button
          onclick={() => work(() => banc.resumeConsolidation(project.name))}
          disabled={working}
        >
          {t('consolidation.resume')}
        </button>
      </div>
    </div>
  {/if}
  {#each asked as file (file.source)}
    <div class="note apart">
      <p>
        {t('consolidation.ask', { name: file.name, size: fileSize(file.bytes) })}
        <br /><small>{file.source}</small>
      </p>
      <div class="actions">
        <button onclick={() => decide(file.source, true)} disabled={working}>
          {t('consolidation.copy')}
        </button>
        <button onclick={() => decide(file.source, false)} disabled={working}>
          {t('consolidation.leave')}
        </button>
      </div>
    </div>
  {/each}
  {#if error}<p class="apart" role="alert">{error}</p>{/if}
{:else}
  <div class="stack">
    <p class="muted">{t('consolidation.intro')}</p>
    {#if error}<p role="alert">{error}</p>{/if}
    {#if block}<p role="alert">{t(block.key, block.values)}</p>{/if}
    {#if listed}
      <label class="check">
        <input
          type="checkbox"
          checked={listed.replace}
          disabled={working}
          onchange={(event) => {
            const replace = event.currentTarget.checked;
            void work(() => banc.setReplacement(project.name, replace));
          }}
        />
        {t('consolidation.replace')}
      </label>
      {#if listed.error}
        <p role="alert">{t('consolidation.failed', { reason: reasonText(listed.error) })}</p>
      {/if}
      {#if groups.length === 0 && asked.length === 0 && refused.length === 0}
        <p class="muted">{t('consolidation.empty')}</p>
      {/if}
      {#each groups as group (group.key)}
        <Listing text={group.key} names={group.names} n={group.n} />
      {/each}
      {#each refused as file (file.source)}
        <div class="actions">
          <p>{t('consolidation.refused', { name: file.name, size: fileSize(file.bytes) })}</p>
          <button class="link" onclick={() => decide(file.source, true)} disabled={working}>
            {t('consolidation.copy')}
          </button>
        </div>
      {/each}
    {:else if working}
      <p class="muted">{t('common.loading')}</p>
    {/if}
  </div>
{/if}

<style>
  .apart {
    margin-top: 12px;
  }
</style>
