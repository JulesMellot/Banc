<!-- One project: where it stands, its main action, and its four tabs. -->
<script lang="ts" module>
  export type Tab = 'media' | 'exports' | 'files' | 'versions';
</script>

<script lang="ts">
  import { getCurrentWebview } from '@tauri-apps/api/webview';
  import { onMount, untrack } from 'svelte';

  import { behindText, type Commands } from '../lib/agent';
  import type { Project } from '../lib/api';
  import { t } from '../lib/i18n';
  import { isAllAtNas, standing, whoIsIn } from '../lib/project';
  import { nextTab } from '../lib/tabs';
  import DiskChoice from './DiskChoice.svelte';
  import ExistingNote from './ExistingNote.svelte';
  import ExportsTab from './ExportsTab.svelte';
  import FilesTab from './FilesTab.svelte';
  import Imports from './Imports.svelte';
  import Keep from './Keep.svelte';
  import MediaTab from './MediaTab.svelte';
  import ProjectNews from './ProjectNews.svelte';
  import type { Projects } from './projects.svelte';
  import Versions from './Versions.svelte';

  let {
    banc,
    projects,
    project,
    me,
    mayRetire,
    resolveOpen,
    resolveHere,
    shown,
    asked,
    given,
    seen,
    onSeen,
    onRenders,
    onExisting,
  }: {
    banc: Commands;
    projects: Projects;
    project: Project;
    me: number;
    mayRetire: boolean;
    resolveOpen: boolean;
    /** Installed on this workstation. */
    resolveHere: boolean;
    shown: boolean;
    /** The tab another screen asked for. */
    asked: Tab | null;
    /** Files to sort, that another screen was given. */
    given: { paths: string[] } | null;
    /** The date of the last conflict the person has seen. */
    seen: number;
    onSeen: () => void;
    onRenders: () => void;
    /** Goes on with a project begun without Banc. */
    onExisting: () => void;
  } = $props();

  const name = $derived(project.title ?? project.name);
  const archived = $derived(project.archived_at != null);
  const tabs = $derived<Tab[]>(
    archived ? ['exports', 'files', 'versions'] : ['media', 'exports', 'files', 'versions'],
  );
  let chosen = $state<Tab>('media');
  const tab = $derived(tabs.includes(chosen) ? chosen : tabs[0]!);
  /** A tab already shown keeps what goes on in it. */
  let visited = $state<Tab[]>([]);

  const last = $derived(projects.states[project.name]);
  const media = $derived(projects.media[project.id] ?? null);
  const here = $derived(last !== undefined);
  const line = $derived(
    [
      archived ? null : standing(last, media, projects.now),
      ...whoIsIn(projects.present, project.id, me),
    ]
      .filter((one) => one !== null)
      .map((one) => t(one.key, one.values))
      .join(' '),
  );
  const late = $derived(
    archived || project.layout !== 'numbered' ? null : behindText(projects.behind, 'this'),
  );
  const opening = $derived(projects.isDoing('open', project));

  /** Files are held over the window. */
  let over = $state(false);
  let dropped = $state.raw<{ paths: string[] } | null>(null);
  const takes = $derived(shown && !archived && !project.erased);

  onMount(() => {
    let stop: (() => void) | undefined;
    let gone = false;
    void getCurrentWebview()
      .onDragDropEvent(({ payload }) => {
        if (payload.type === 'enter') {
          over = takes && payload.paths.length > 0;
        } else if (payload.type !== 'over') {
          over = false;
        }
        if (payload.type === 'drop' && takes && payload.paths.length > 0) {
          chosen = 'media';
          dropped = { paths: payload.paths };
        }
      })
      .then((unlisten) => {
        stop = unlisten;
        if (gone) {
          unlisten();
        }
      });
    return () => {
      gone = true;
      stop?.();
    };
  });

  const id = $props.id();

  $effect(() => {
    if (given !== null) {
      chosen = 'media';
      dropped = given;
    }
  });
  $effect(() => {
    if (asked !== null) {
      chosen = asked;
    }
  });
  $effect(() => {
    if (shown && !untrack(() => visited).includes(tab)) {
      visited = [...untrack(() => visited), tab];
    }
  });
  // What is here changes with each synchronization.
  $effect(() => {
    void last?.at;
    void last?.keep;
    if (shown && !project.erased) {
      untrack(() => void projects.lookAtMedia(project));
    }
  });

  function onkeydown(event: KeyboardEvent) {
    const next = nextTab(event.key, tabs.indexOf(tab), tabs.length);
    if (next !== null) {
      event.preventDefault();
      chosen = tabs[next]!;
      document.getElementById(`${id}-${chosen}`)?.focus();
    }
  }
</script>

<header class="head">
  <div>
    <h1 class={{ long: name.length > 32 }} title={name}>{name}</h1>
    <p>
      {#if archived}
        {t(project.erased ? 'projects.erased_here' : 'projects.archived_note')}
      {:else}
        {line}
      {/if}
    </p>
  </div>
  {#if !archived && resolveHere}
    <button
      class="primary"
      onclick={() => projects.withDisk(project, () => void projects.open(project, false))}
      disabled={projects.busy}
      aria-busy={opening}
    >
      {opening ? t('open.busy') : t('open.action')}
    </button>
  {/if}
</header>

{#if !project.erased}
  {#if projects.choice?.project === project.id}
    <div class="note">
      <DiskChoice
        {banc}
        list={projects.choice.list}
        onReady={projects.onDisk}
        onCancel={() => (projects.choice = null)}
      />
    </div>
  {/if}
  {#if late}<p class="warn">{t(late.key, late.values)}</p>{/if}
  <ProjectNews {projects} {project} {media} {resolveOpen} {seen} {onSeen} />
  {#key project.id}<Keep {projects} {project} {media} />{/key}
  {#if here && !archived && resolveHere}
    <ExistingNote {banc} {project} {shown} disabled={projects.busy} onSee={onExisting} />
  {/if}
  {#if here && !archived && resolveHere}<Imports
      {banc}
      {projects}
      {project}
      part="questions"
    />{/if}

  <div class="tabs" role="tablist" aria-label={t('projects.tabs')}>
    {#each tabs as one (one)}
      <button
        role="tab"
        id="{id}-{one}"
        aria-selected={tab === one}
        aria-controls="{id}-{one}-panel"
        tabindex={tab === one ? 0 : -1}
        onclick={() => (chosen = one)}
        {onkeydown}
      >
        {t(`projects.tab.${one}`)}
      </button>
    {/each}
  </div>
  {#each visited as one (one)}
    <div role="tabpanel" id="{id}-{one}-panel" aria-labelledby="{id}-{one}" hidden={tab !== one}>
      {#if one === 'media'}
        <MediaTab
          {banc}
          {projects}
          {project}
          {media}
          atNas={isAllAtNas(project)}
          {resolveOpen}
          {resolveHere}
          {dropped}
          shown={shown && tab === one}
        />
      {:else if one === 'exports'}
        <ExportsTab
          {banc}
          {projects}
          {project}
          {mayRetire}
          {resolveOpen}
          shown={shown && tab === one}
          {onRenders}
        />
      {:else if one === 'files'}
        <FilesTab {banc} {projects} {project} {media} {mayRetire} shown={shown && tab === one} />
      {:else}
        <Versions
          {banc}
          project={project.name}
          now={projects.now}
          disabled={projects.busy}
          {archived}
          shown={shown && tab === one}
        />
      {/if}
    </div>
  {/each}
{/if}

{#if over && takes}
  <div class="over" role="status">
    <p><strong>{t('drop.over', { project: name })}</strong></p>
    <p>{t('drop.over_hint')}</p>
  </div>
{/if}

<style>
  .over {
    position: fixed;
    inset: 0;
    z-index: 10;
    display: grid;
    align-content: center;
    justify-items: center;
    gap: 8px;
    padding: 24px;
    text-align: center;
    background: var(--bg);
    outline: 2px dashed var(--muted);
    outline-offset: -16px;
  }
  .over strong {
    font-size: 20px;
    overflow-wrap: anywhere;
  }
  h1.long {
    display: -webkit-box;
    overflow: hidden;
    font-size: 20px;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 3;
    line-clamp: 3;
  }
  .tabs {
    display: flex;
    gap: 20px;
    margin: 20px 0 18px;
    border-bottom: 1px solid var(--line);
  }
  .tabs button {
    min-height: 32px;
    margin-bottom: -1px;
    padding: 0 0 9px;
    font-weight: 400;
    color: var(--muted);
    background: none;
    border: 0;
    border-bottom: 2px solid transparent;
    border-radius: 0;
  }
  .tabs button:hover {
    color: var(--fg);
    background: none;
  }
  .tabs button[aria-selected='true'] {
    font-weight: 600;
    color: var(--fg);
    border-color: var(--fg);
  }
  .note {
    margin-top: 16px;
  }
</style>
