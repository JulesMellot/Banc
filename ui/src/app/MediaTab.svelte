<!-- The media of a project, drawn as the tracks of a timeline, then its cards. -->
<script lang="ts">
  import type { Commands } from '../lib/agent';
  import type { Project } from '../lib/api';
  import { t } from '../lib/i18n';
  import { tracks, type Media, type Track } from '../lib/project';
  import Cards from './Cards.svelte';
  import Originals from './Originals.svelte';
  import type { Projects } from './projects.svelte';
  import Rushes from './Rushes.svelte';
  import Tracks from './Tracks.svelte';

  let {
    banc,
    projects,
    project,
    media,
    atNas,
    resolveOpen,
    shown,
  }: {
    banc: Commands;
    projects: Projects;
    project: Project;
    media: Media | null;
    atNas: boolean;
    resolveOpen: boolean;
    shown: boolean;
  } = $props();

  const all = $derived<Track[]>(media === null ? [] : tracks(media, atNas));
  const error = $derived(projects.mediaError[project.id] ?? '');
  const here = $derived(projects.isHere(project));
  /** The originals of the timeline are offered beside the ones not here. */
  const offered = $derived(
    here && all.some((track) => track.name === 'original' && track.away.files > 0)
      ? 'original'
      : null,
  );
  let originals = $state(0);
</script>

{#snippet fetchOriginals()}
  <button class="link" onclick={() => (originals += 1)} disabled={projects.busy}>
    {t('originals.action')}
  </button>
{/snippet}

{#if error}
  <p role="alert">{t('media.failed', { reason: error })}</p>
  {@render fetchOriginals()}
{:else if media === null}
  <p class="muted">{t('common.loading')}</p>
{:else if all.length === 0}
  <p class="muted">{t('media.empty')}</p>
{:else}
  <Tracks tracks={all} {offered} offer={fetchOriginals} />
{/if}
{#if originals > 0}
  {#key originals}
    <Originals
      {banc}
      project={project.name}
      disabled={projects.busy}
      onFetch={(files) => projects.fetchFiles(project, files)}
      onClose={() => (originals = 0)}
    />
  {/key}
{/if}

<Cards
  {banc}
  project={project.name}
  now={projects.now}
  {shown}
  withDisk={(then) => projects.withDisk(project, then)}
  onSend={() => void projects.sync(project, false)}
  onPublished={() => void projects.load().then(() => projects.lookAtMedia(project))}
/>
{#if here}
  <Rushes {banc} project={project.name} {resolveOpen} now={projects.now} {shown} />
{/if}
