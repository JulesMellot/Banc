<!-- A NAS: its disk, what takes the space, what it lacks, and its projects. -->
<script lang="ts">
  import { onMount } from 'svelte';

  import { api, type Depot, type DepotSpace } from '../lib/api';
  import {
    absences,
    absentCount,
    bySize,
    completeness,
    lack,
    onlyHere,
    owned,
    projectBytes,
    slices,
    usesText,
    type Owner,
  } from '../lib/depot';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import { hrefOf, type NasRoute } from '../lib/routes';
  import { dayText } from '../lib/when';
  import { again } from './again.svelte';
  import Head from './Head.svelte';
  import NasSearch from './NasSearch.svelte';
  import type { Team } from './team.svelte';

  let {
    team,
    depot,
    depots,
    route,
  }: { team: Team; depot: Depot; depots: Depot[]; route: NasRoute } = $props();

  let space = $state.raw<DepotSpace | null>(null);

  const OWNERS: Owner[] = ['projects', 'banc', 'elsewhere'];
  const parts = $derived(space ? slices(space) : []);
  const largest = $derived(Math.max(1, ...parts.map((part) => part.bytes)));
  const absent = $derived(space ? absentCount(space.expected) : 0);
  const disk = $derived(depot.storage);
  const only = $derived(onlyHere(team.safety?.machines.find((one) => one.id === depot.id)));

  async function read() {
    await team.attempt(async () => {
      space = await api.depotSpace(depot.id);
    });
  }

  onMount(read);
  // The server looks at every file for it: not each minute.
  again(() => team.now, read, 5 * 60);
</script>

<Head title={depot.name} intro={depot.connected ? t('machine.online') : undefined} />

{#if depots.length > 1}
  <p class="actions which" aria-label={t('nas.which')} role="group">
    {#each depots as one (one.id)}
      <a
        href={hrefOf({ page: 'nas', depot: one.id })}
        aria-current={one.id === depot.id ? 'true' : undefined}
      >
        {one.name}
      </a>
    {/each}
  </p>
{/if}

<NasSearch {route} label={t('nas.search_all')} />

{#if !space}
  {#if !team.error}<p class="muted gap" aria-live="polite">{t('common.loading')}</p>{/if}
{:else}
  {#if absent > 0}
    <div class="note gap">
      <div>
        <strong>{t('nas.absent', { n: absent })}</strong>
        <p class="why">
          {#each absences(space.expected, depot.connected) as line (line.text)}
            <span class={line.tone}>{line.text}</span>
          {/each}
          <span class="muted">
            {t('nas.absent_size', { size: fileSize(space.expected.absent_bytes) })}
          </span>
        </p>
      </div>
      <a class="button" href={hrefOf({ ...route, absent: true })}>
        {t('nas.absent_see', { n: absent })}
      </a>
    </div>
  {:else}
    {const line = $derived(completeness(space.expected, depot))}
    <p class="gap {line.tone}">{line.text}</p>
  {/if}

  {#each only as line (line.text)}
    <p class="wide {line.tone}">
      {line.text}
      <a href={hrefOf({ page: 'files' })}>{t('common.see')}</a>
    </p>
  {/each}

  <h2 class="part">{t('nas.disk')}</h2>
  {#if disk?.missing}
    <p class="warn">{t('space.missing')}</p>
  {:else if disk && disk.total > 0}
    <p class="free">
      {t('space.free', { free: fileSize(disk.available), total: fileSize(disk.total) })}
    </p>
    <div class="disk" aria-hidden="true">
      {#each OWNERS as owner (owner)}
        {const bytes = $derived(owned(parts, owner))}
        {#if bytes > 0}<span class={owner} style:flex-basis="{(bytes / disk.total) * 100}%"
          ></span>{/if}
      {/each}
    </div>
    {#if depot.low}<p class="warn">{t('nas.disk_low')}</p>{/if}
  {:else}
    <p class="muted wide">{t('nas.disk_unknown')}</p>
  {/if}

  {#if parts.length > 0}
    <h2 class="part">{t('nas.space')}</h2>
    <table class="parts">
      <thead class="sr">
        <tr><th>{t('nas.what')}</th><th>{t('media.size')}</th></tr>
      </thead>
      <tbody>
        {#each parts as part (part.what)}
          <tr>
            <td>{t(`nas.use.${part.what}`)}</td>
            <td class="bar" aria-hidden="true">
              <span class={part.owner} style:width="{(part.bytes / largest) * 100}%"></span>
            </td>
            <td class="n">{fileSize(part.bytes)}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}

  <h2 class="part">{t('nav.projects')}</h2>
  {#if space.projects.length === 0}
    <p class="muted">{t('nas.projects_empty')}</p>
  {:else}
    <table class="lines">
      <thead>
        <tr>
          <th>{t('projects.column.name')}</th>
          <th>{t('nas.state')}</th>
          <th class="n">{t('media.size')}</th>
        </tr>
      </thead>
      <tbody>
        {#each bySize(space.projects) as project (project.id)}
          {const line = $derived(
            lack({ absent: absentCount(project), unsure: project.unsure }, depot),
          )}
          <tr>
            <td class="name">
              <a href={hrefOf({ ...route, project: project.id })}>{project.name}</a>
              {#if project.archived}<small>{t('nas.archived')}</small>{/if}
              <br /><small>{usesText(project)}</small>
            </td>
            <td class="state {line ? line.tone : 'muted'}">
              {line ? line.text : t('nas.file_count', { n: project.files })}
            </td>
            <td class="n muted">{fileSize(projectBytes(project))}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}

  {#if space.checks.files > 0}
    <p class="muted wide gap">
      {space.checks.never > 0
        ? t('nas.checking', { n: space.checks.never, total: space.checks.files })
        : t('nas.checked', { day: dayText(space.checks.oldest, team.now) })}
    </p>
  {/if}
{/if}

<style>
  .gap {
    margin-top: 22px;
  }
  .which {
    margin-bottom: 16px;
  }
  .which a:not([aria-current]) {
    font-weight: 400;
    color: var(--muted);
  }
  .which a[aria-current] {
    text-decoration: none;
  }
  .why {
    display: flex;
    flex-wrap: wrap;
    gap: 0 8px;
  }
  .free {
    font-size: 17px;
    font-weight: 600;
  }
  /* Filled is taken, outlined is free. */
  .disk {
    display: flex;
    height: 16px;
    margin: 10px 0 6px;
    overflow: hidden;
    border: 1px solid var(--edge);
    border-radius: 3px;
  }
  .disk span {
    flex: 0 0 auto;
    min-width: 2px;
  }
  .projects {
    background: var(--clip-a);
  }
  .banc {
    background: var(--clip-b);
  }
  .elsewhere {
    background: var(--edge);
  }
  .parts {
    margin-top: 8px;
  }
  .parts td:first-child {
    padding-right: 32px;
  }
  .parts .bar {
    width: 100%;
  }
  .parts td {
    white-space: nowrap;
  }
  .state {
    white-space: nowrap;
  }
  .bar span {
    display: block;
    min-width: 2px;
    height: 8px;
    border-radius: 2px;
  }
  @media (max-width: 640px) {
    .parts .bar {
      display: none;
    }
    .name {
      grid-column: 1 / -1;
    }
  }
</style>
