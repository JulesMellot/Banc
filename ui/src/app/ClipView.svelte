<!-- One clip: its picture, which plays, and what the camera wrote. -->
<script lang="ts">
  import { convertFileSrc } from '@tauri-apps/api/core';

  import type { Commands } from '../lib/agent';
  import { notReceived } from '../lib/agent';
  import type { Project } from '../lib/api';
  import { factLines, fileHere, noPicture, pictures, toFetch, type Clip } from '../lib/find';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import { locale } from '../lib/i18n/current.svelte';
  import { fileSize } from '../lib/manifest';
  import ClipNote from './ClipNote.svelte';
  import type { Said } from './noting.svelte';
  import type { Projects } from './projects.svelte';

  let {
    banc,
    projects,
    project,
    clip,
    onNoted,
  }: {
    banc: Commands;
    projects: Projects;
    project: Project;
    clip: Clip;
    onNoted: (path: string, said: Said) => void;
  } = $props();

  /** `ui/src-tauri/src/clips.rs` answers there. The time makes the first
   * image appear before one plays. */
  const address = (path: string) =>
    `${convertFileSrc(`${project.name}/${path}`, 'banc-clip')}#t=0.001`;

  /** The web view could not read them. */
  let failed = $state.raw<string[]>([]);
  let fetching = $state(false);
  let error = $state('');

  const picture = $derived(pictures(clip).find((path) => !failed.includes(path)));
  const why = $derived(noPicture(clip));
  const file = $derived(fileHere(clip));
  const wanted = $derived(project.archived_at != null ? null : toFetch(clip));
  const facts = $derived(factLines(clip.facts, locale()));

  async function show(path: string) {
    error = '';
    try {
      await banc.showClip(project.name, path);
    } catch (e) {
      error = errorMessage(e);
    }
  }

  async function bring(path: string) {
    fetching = true;
    error = '';
    try {
      const missing = notReceived([path], await projects.fetchFiles(project, [path]));
      if (missing.length > 0) error = t('find.not_received');
    } catch (e) {
      error = errorMessage(e);
    }
    fetching = false;
  }
</script>

<div class="clip">
  <div class="picture">
    {#if picture}
      {#key picture}
        <!-- svelte-ignore a11y_media_has_caption -->
        <video
          src={address(picture)}
          controls
          preload="metadata"
          onerror={() => (failed = [...failed, picture])}
        ></video>
      {/key}
    {:else}
      <p class="muted">{t(why.key, why.values)}</p>
    {/if}
    <div class="actions">
      {#if file}
        <button onclick={() => show(file)}>{t('find.show')}</button>
      {/if}
      {#if wanted}
        <button
          onclick={() => bring(wanted.path)}
          disabled={projects.busy || fetching}
          aria-busy={fetching}
        >
          {#if fetching}
            {t('find.fetching')}
          {:else}
            {wanted.proxy ? t('find.fetch_proxy') : t('find.fetch', { size: fileSize(clip.size) })}
          {/if}
        </button>
      {/if}
    </div>
    {#if error}<p role="alert">{error}</p>{/if}
  </div>
  <div>
    {#key clip.path}
      <ClipNote
        {banc}
        project={project.name}
        {clip}
        disabled={project.archived_at != null}
        onSaved={onNoted}
      />
    {/key}
    {#if facts.length === 0}
      <p class="muted">{t('find.no_facts')}</p>
    {:else}
      <dl>
        {#each facts as fact (fact.label)}
          <dt>{t(fact.label)}</dt>
          <dd>
            {fact.parts
              .map((part) => (typeof part === 'string' ? part : t(part.key, part.values)))
              .join(', ')}
          </dd>
        {/each}
      </dl>
    {/if}
  </div>
</div>

<style>
  .clip {
    display: grid;
    grid-template-columns: minmax(0, 3fr) minmax(200px, 2fr);
    gap: 20px;
    padding: 8px 0 18px;
  }
  .picture {
    display: grid;
    gap: 10px;
    align-content: start;
    min-width: 0;
  }
  video {
    display: block;
    width: 100%;
    max-height: 46vh;
    background: var(--side);
  }
  dl {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    gap: 4px 14px;
    align-content: start;
    margin: 0;
    font-size: 13px;
  }
  dt {
    color: var(--muted);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  @media (max-width: 760px) {
    .clip {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
