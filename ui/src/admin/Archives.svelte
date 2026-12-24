<script lang="ts">
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import { hrefOf } from '../lib/routes';
  import { dayText } from '../lib/when';
  import Head from './Head.svelte';
  import type { Team } from './team.svelte';

  let { team }: { team: Team } = $props();

  const archived = $derived(
    team.projects
      .filter((project) => project.archived_at != null)
      .sort((a, b) => b.archived_at! - a.archived_at!),
  );
</script>

<Head
  title={t('window.archives')}
  intro={t('projects.archived_help')}
  back={{ page: 'projects', text: t('nav.projects') }}
/>
{#if archived.length === 0}
  <p class="muted">{t('projects.archived_none')}</p>
{:else}
  <table class="lines">
    <thead>
      <tr>
        <th>{t('projects.column.name')}</th>
        <th>{t('projects.archived')}</th>
        <th class="n">{t('projects.column.size')}</th>
      </tr>
    </thead>
    <tbody>
      {#each archived as project (project.id)}
        <tr>
          <td>
            <a href={hrefOf({ page: 'project', id: project.id })}>
              {project.title ?? project.name}
            </a>
          </td>
          <td class="muted">
            {dayText(project.archived_at ?? null, team.now)}
            {#if project.erased}· {t('projects.erased')}{/if}
          </td>
          <td class="n muted">{project.erased ? '' : fileSize(project.bytes)}</td>
        </tr>
      {/each}
    </tbody>
  </table>
{/if}
