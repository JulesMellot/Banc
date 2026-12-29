<!-- Where a folder or a file is, with a way back to each folder above. -->
<script lang="ts">
  import type { Depot, ProjectName } from '../lib/api';
  import { crumbs } from '../lib/depot';
  import { t } from '../lib/i18n';
  import { hrefOf, type NasRoute } from '../lib/routes';

  let {
    depot,
    route,
    project,
    folder,
    versions = false,
  }: {
    depot: Depot;
    route: NasRoute;
    project: ProjectName | null;
    /** The folders above what the page shows. */
    folder: string | null;
    versions?: boolean;
  } = $props();

  const base = $derived<NasRoute>(
    route.depot === undefined ? { page: 'nas' } : { page: 'nas', depot: route.depot },
  );
</script>

<nav aria-label={t('nas.path')}>
  <ol class="plain">
    <li><a href={hrefOf(base)}>{depot.name}</a></li>
    {#if project && folder !== null}
      <li><a href={hrefOf({ ...base, project: project.id })}>{project.name}</a></li>
      {#each crumbs(folder) as one (one.folder)}
        <li>
          <a href={hrefOf({ ...base, project: project.id, folder: one.folder })}>{one.name}</a>
        </li>
      {/each}
      {#if versions}
        <li>
          <a href={hrefOf({ ...base, project: project.id, versions: true })}>
            {t('nas.versions')}
          </a>
        </li>
      {/if}
    {/if}
  </ol>
</nav>

<style>
  ol {
    display: flex;
    flex-wrap: wrap;
    gap: 0 8px;
    margin-bottom: 8px;
    color: var(--muted);
  }
  li {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  li + li::before {
    content: '/' / '';
    margin-right: 8px;
  }
  a {
    display: inline-block;
    min-height: 24px;
    font-weight: 400;
    color: var(--muted);
    text-decoration-color: transparent;
  }
  a:hover {
    color: var(--fg);
  }
</style>
