<!-- The projects of the team, one line each. -->
<script lang="ts">
  import { copiesOf } from '../lib/home';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import { hrefOf } from '../lib/routes';
  import Head from './Head.svelte';
  import type { Team } from './team.svelte';

  let { team }: { team: Team } = $props();

  const current = $derived(team.projects.filter((project) => project.archived_at == null));
  const archived = $derived(team.projects.length - current.length);
</script>

<Head title={t('nav.projects')} />

{#if current.length === 0}
  <p class="muted wide">{t('projects.admin_empty')}</p>
{:else}
  <table class="lines">
    <thead>
      <tr>
        <th>{t('projects.column.name')}</th>
        <th>{t('safety.copies')}</th>
        <th class="n">{t('projects.column.size')}</th>
      </tr>
    </thead>
    <tbody>
      {#each current as project (project.id)}
        {const copies = $derived(
          copiesOf(team.safety?.projects.find((one) => one.id === project.id)),
        )}
        <tr>
          <td>
            <a href={hrefOf({ page: 'project', id: project.id })}>
              {project.title ?? project.name}
            </a>
          </td>
          <td>
            {#if copies}
              <span class={copies.tone}>{t(copies.text.key, copies.text.values)}</span>
            {:else if team.safety === undefined}
              <span class="muted">{t('copies.counting')}</span>
            {:else}
              <span class="muted">{t('copies.unknown')}</span>
            {/if}
          </td>
          <td class="n muted">{fileSize(project.bytes)}</td>
        </tr>
      {/each}
    </tbody>
  </table>
{/if}

<div class="quiet">
  {#if archived > 0}
    <a href={hrefOf({ page: 'archives' })}>{t('projects.see_archived', { n: archived })}</a>
  {/if}
  <a href={hrefOf({ page: 'templates' })}>{t('templates.title')}</a>
</div>

<style>
  @media (max-width: 640px) {
    td.n {
      text-align: left;
    }
  }
</style>
