<!-- The projects of the team, then what belongs to this workstation. -->
<script lang="ts" module>
  export type Screen =
    | { name: 'project'; id: number }
    | {
        name:
          | 'today'
          | 'shots'
          | 'report'
          | 'new'
          | 'archives'
          | 'renders'
          | 'station'
          | 'sign'
          | 'key';
      }
    /** `project`: one that was begun already, to go on with. */
    | { name: 'existing'; project: string | null }
    | { name: 'erase'; wake: number };
</script>

<script lang="ts">
  import type { Project } from '../lib/api';
  import { t } from '../lib/i18n';
  import { others } from '../lib/project';
  import type { Projects } from './projects.svelte';
  import type { Renders } from './renders.svelte';

  let {
    projects,
    renders,
    toSee,
    me,
    works,
    camera,
    sun,
    shown,
    onGo,
    onSun,
  }: {
    projects: Projects;
    renders: Renders;
    toSee: number;
    me: number;
    works: boolean;
    /** A camera assistant: the shoot first, then the projects. */
    camera: boolean;
    /** The light theme, to read outdoors. */
    sun: boolean;
    shown: Screen;
    onGo: (screen: Screen) => void;
    onSun: () => void;
  } = $props();

  const isShown = (name: Screen['name'], id?: number) =>
    shown.name === name && (shown.name !== 'project' || shown.id === id);
  /** An archived project is opened from its list. */
  const inArchives = $derived(
    shown.name === 'archives' ||
      (shown.name === 'project' && projects.archived.some((one) => one.id === shown.id)),
  );

  function people(project: Project): string {
    const names = others(projects.present, project.id, me).map((one) => one.user);
    const here = projects.present.some(
      (one) => one.project === project.id && one.machine_id === me,
    );
    return [...(here ? [t('window.here')] : []), ...names].join(', ');
  }
</script>

{#snippet item(label: string, screen: Screen, current: boolean, detail = '')}
  <button aria-current={current ? 'page' : undefined} onclick={() => onGo(screen)}>
    <span class="label" title={label}>{label}</span>
    {#if detail}<small title={detail}>{detail}</small>{/if}
  </button>
{/snippet}

<nav aria-label={t('window.navigation')}>
  <div class="brand">{t('app.name')}</div>
  {#if camera}
    <div class="shoot">
      {@render item(t('today.title'), { name: 'today' }, isShown('today'))}
      {@render item(t('shots.title'), { name: 'shots' }, isShown('shots'))}
      {@render item(t('report.title'), { name: 'report' }, isShown('report'))}
    </div>
  {/if}
  <div class="projects">
    {#if works}
      <small id="nav-projects">{t('window.projects')}</small>
      <ul class="plain" aria-labelledby="nav-projects">
        {#each projects.active as project (project.id)}
          <li>
            {@render item(
              project.title ?? project.name,
              { name: 'project', id: project.id },
              isShown('project', project.id),
              people(project),
            )}
          </li>
        {/each}
      </ul>
      {@render item(t('window.new'), { name: 'new' }, isShown('new'))}
      {#if !camera}
        {@render item(
          t('window.existing'),
          { name: 'existing', project: null },
          isShown('existing'),
        )}
      {/if}
      {#if projects.archived.length > 0}
        {@render item(t('window.archives'), { name: 'archives' }, inArchives)}
      {/if}
    {/if}
  </div>
  <div class="mine">
    {#if camera}
      <button onclick={onSun}>{t(sun ? 'window.dark' : 'window.sun')}</button>
    {:else if works}
      {@render item(
        t('window.renders'),
        { name: 'renders' },
        isShown('renders'),
        renders.running > 0
          ? t('window.renders_running', { n: renders.running })
          : renders.waiting > 0
            ? t('window.renders_waiting', { n: renders.waiting })
            : '',
      )}
    {/if}
    {@render item(
      t('window.station'),
      { name: 'station' },
      ['station', 'sign', 'erase', 'key'].includes(shown.name),
      toSee > 0 ? t('window.to_see', { n: toSee }) : '',
    )}
  </div>
</nav>

<style>
  nav {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-height: 0;
    padding: 18px 10px 12px;
    background: var(--side);
  }
  .brand {
    padding: 0 10px 16px;
    font-size: 16px;
    font-weight: 700;
    font-stretch: 118%;
  }
  .projects {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }
  .mine {
    display: grid;
    gap: 1px;
    padding-top: 10px;
    border-top: 1px solid var(--line);
  }
  .shoot {
    display: grid;
    gap: 1px;
    padding-bottom: 12px;
  }
  .shoot button {
    font-size: 15px;
    color: var(--fg);
  }
  .projects > small {
    display: block;
    padding: 0 10px 6px;
    font-size: 12px;
  }
  button {
    justify-content: space-between;
    gap: 8px;
    width: 100%;
    min-height: 34px;
    padding: 7px 10px;
    font-weight: 400;
    text-align: left;
    color: var(--muted);
    background: none;
  }
  button:hover:not(:disabled) {
    color: var(--fg);
    background: none;
  }
  button[aria-current] {
    font-weight: 600;
    color: var(--fg);
    background: var(--raised);
  }
  button[aria-current]:hover:not(:disabled) {
    background: var(--raised);
  }
  button:focus-visible {
    outline-offset: -2px;
  }
  .label {
    /* Two lines of a long name: the header has the rest. */
    display: -webkit-box;
    min-width: 0;
    overflow: hidden;
    overflow-wrap: anywhere;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
  }
  button small {
    flex: 0 1 auto;
    max-width: 55%;
    overflow: hidden;
    font-size: 12px;
    font-weight: 400;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
