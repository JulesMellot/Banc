<!-- The media of a project, drawn as the tracks of a timeline, then its cards. -->
<script lang="ts">
  import type { Commands } from '../lib/agent';
  import type { Project } from '../lib/api';
  import { t } from '../lib/i18n';
  import { tracks, type Media, type Track } from '../lib/project';
  import Arrivals from './Arrivals.svelte';
  import Cards from './Cards.svelte';
  import Find from './Find.svelte';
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
    resolveHere,
    dropped,
    shown,
  }: {
    banc: Commands;
    projects: Projects;
    project: Project;
    media: Media | null;
    atNas: boolean;
    resolveOpen: boolean;
    /** Installed on this workstation. */
    resolveHere: boolean;
    /** What was last dropped on the window. */
    dropped: { paths: string[] } | null;
    shown: boolean;
  } = $props();

  const all = $derived<Track[]>(media === null ? [] : tracks(media, atNas));
  const error = $derived(projects.mediaError[project.id] ?? '');
  const here = $derived(projects.isHere(project));
  /** The originals of the timeline are offered beside the ones not here. */
  const offered = $derived(
    here && resolveHere && all.some((track) => track.name === 'original' && track.away.files > 0)
      ? 'original'
      : null,
  );
  /** Shot images, here or not: there is something to look for. */
  const filmed = $derived(all.some(({ name }) => name === 'original' || name === 'proxy'));
  let finding = $state(false);
  let originals = $state(0);
  /** Files were copied: the cards and Resolve have something new. */
  let copies = $state(0);

  /** Dropped on the window, or chosen as a card and more than that. */
  let given = $state.raw<{ paths: string[] } | null>(null);
  $effect(() => {
    if (dropped) given = dropped;
  });

  const refresh = () => void projects.load().then(() => projects.lookAtMedia(project));
</script>

{#snippet fetchOriginals()}
  <button class="link" onclick={() => (originals += 1)} disabled={projects.busy}>
    {t('originals.action')}
  </button>
{/snippet}

{#if filmed}
  {#key project.id}
    <Find {banc} {projects} {project} changed={projects.synced} bind:finding />
  {/key}
{/if}
<div hidden={finding}>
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
    {copies}
    main={!resolveHere}
    onSort={(source) => (given = { paths: [source] })}
    withDisk={(then) => projects.withDisk(project, then)}
    onSend={() => void projects.sync(project)}
    onPublished={() => {
      copies += 1;
      refresh();
    }}
  />
  <Arrivals
    {banc}
    project={project.name}
    dropped={given}
    {shown}
    withDisk={(then) => projects.withDisk(project, then)}
    onCopied={() => {
      copies += 1;
      refresh();
    }}
    onSend={() => void projects.sync(project)}
  />
  <!-- Nothing to do there without it, as on the laptop of a shoot. -->
  {#if here && resolveHere}
    <Rushes
      {banc}
      project={project.name}
      onProxies={project.on_proxies}
      {resolveOpen}
      now={projects.now}
      {shown}
      {copies}
    />
  {/if}
</div>
