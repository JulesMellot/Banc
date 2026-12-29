<!-- The exports of a project, and a render asked to the team. -->
<script lang="ts">
  import type { Commands } from '../lib/agent';
  import type { Project } from '../lib/api';
  import Exports from '../lib/Exports.svelte';
  import { t } from '../lib/i18n';
  import AskRender from './AskRender.svelte';
  import Comments from './Comments.svelte';
  import type { Projects } from './projects.svelte';

  let {
    banc,
    projects,
    project,
    mayRetire,
    resolveOpen,
    shown,
    onRenders,
  }: {
    banc: Commands;
    projects: Projects;
    project: Project;
    mayRetire: boolean;
    resolveOpen: boolean;
    shown: boolean;
    onRenders: () => void;
  } = $props();

  const archived = $derived(project.archived_at != null);
</script>

{#if !archived}
  {#if projects.isHere(project)}
    <AskRender {banc} project={project.name} {resolveOpen} disabled={projects.busy} {onRenders} />
  {:else}
    <div class="part"><h2>{t('renders.title')}</h2></div>
  {/if}
{/if}
<Exports
  files={(search, retired, before) => banc.projectFiles(project.id, search, retired, before)}
  renders={archived ? null : () => banc.renders(project.name)}
  layout={project.layout ?? 'classic'}
  refile={mayRetire && !archived && projects.isHere(project)
    ? () => banc.refileExports(project.name)
    : null}
  now={projects.now}
  {shown}
/>
{#if !archived && projects.isHere(project)}
  <Comments
    {banc}
    project={project.name}
    now={projects.now}
    {resolveOpen}
    disabled={projects.busy}
  />
{/if}
