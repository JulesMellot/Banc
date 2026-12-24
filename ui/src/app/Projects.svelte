<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { onMount } from 'svelte';

  import {
    asksForDisk,
    isLow,
    isOld,
    openBlock,
    openNotes,
    openProgress,
    whoIsIn,
    type Commands,
    type DiskList,
    type FreedChoice,
    type OpenProgress,
    type OpenResult,
    type Presence,
    type SyncProgress,
    type SyncState,
    type VolumeSpace,
    type VolumeState,
  } from '../lib/agent';
  import type { Project, ProjectTemplate } from '../lib/api';
  import { errorMessage, nowSeconds, relativeTime } from '../lib/format';
  import { hasMessage, t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import AskRender from './AskRender.svelte';
  import Consolidation from './Consolidation.svelte';
  import DiskChoice from './DiskChoice.svelte';
  import Space from './Space.svelte';
  import Exports from '../lib/Exports.svelte';
  import Files, { type FileActions } from '../lib/Files.svelte';
  import Ingest from './Ingest.svelte';
  import Leave from './Leave.svelte';
  import Originals from './Originals.svelte';
  import Rushes from './Rushes.svelte';
  import Versions from './Versions.svelte';

  /** Synchronizations also run without the window: it looks at their result. */
  const LOOK_EVERY_MS = 5000;

  /** Workstations say what they have open every minute. */
  const PRESENCE_EVERY_MS = 30_000;

  let {
    banc,
    me,
    volume,
    mayRetire,
    resolveOpen,
    onSynced,
  }: {
    banc: Commands;
    me: number;
    volume: VolumeState;
    mayRetire: boolean;
    resolveOpen: boolean;
    onSynced: () => void;
  } = $props();

  let projects = $state<Project[] | null>(null);
  let name = $state('');
  let error = $state('');
  let creating = $state(false);
  let templates = $state<ProjectTemplate[]>([]);
  let template = $state<number | null>(null);
  let syncing = $state<number | null>(null);
  let progress = $state<SyncProgress | null>(null);
  let opening = $state<number | null>(null);
  let openingState = $state<OpenProgress | null>(null);
  /** How the last opening ended, and of which project. */
  let opened = $state<{ project: number; result: OpenResult } | null>(null);
  /** The question about the disk, and what waits for its answer. */
  let choice = $state<{ list: DiskList; then: () => void } | null>(null);
  /** What was said about the freed files, for the questions that follow. */
  let freedChoice = $state<FreedChoice | null>(null);
  let looking = $state(false);
  /** The state in `volume` comes every few seconds. */
  let chosen = $state(false);
  /** Files are being deleted here, or looked at. */
  let freeing = $state(false);
  let leaving = $state(false);
  const busy = $derived(
    syncing !== null || opening !== null || looking || choice !== null || freeing || leaving,
  );
  /** Nothing is made in an archived project any more: it is shown apart. */
  const active = $derived((projects ?? []).filter((project) => project.archived_at == null));
  const archived = $derived((projects ?? []).filter((project) => project.archived_at != null));
  let states = $state<Record<string, SyncState>>({});
  let present = $state<Presence[]>([]);
  let space = $state<VolumeSpace | null>(null);
  let now = $state(nowSeconds());

  async function load() {
    try {
      projects = await banc.projects();
      error = '';
    } catch (e) {
      error = errorMessage(e);
    }
    // An older server has none.
    templates = await banc.projectTemplates().catch(() => []);
    if (!templates.some((one) => one.id === template)) {
      template = templates[0]?.id ?? null;
    }
    await Promise.all([look(), lookForPeople(), measure()]);
  }

  /** Only when the window opens and after some work: nothing at rest. */
  async function measure() {
    space = await banc
      .volumeSpace((projects ?? []).map((project) => project.name))
      .catch(() => null);
  }

  async function lookForPeople() {
    // An older server does not know.
    present = await banc.projectPresence().catch(() => []);
  }

  async function look() {
    now = nowSeconds();
    try {
      states = await banc.projectStates((projects ?? []).map((project) => project.name));
    } catch {
      // Shown as they were. The next look comes soon.
    }
  }

  function reason(code: string): string {
    const key = `error.${code}`;
    return hasMessage(key) ? t(key) : t('error.unknown');
  }

  async function create(event: SubmitEvent) {
    event.preventDefault();
    creating = true;
    try {
      await banc.createProject(name.trim(), template);
      name = '';
      await load();
    } catch (e) {
      error = errorMessage(e);
    }
    creating = false;
  }

  /** The first files on this workstation need a disk: asked once, here. */
  async function withDisk(then: () => void) {
    if (volume !== 'absent' || chosen) {
      then();
      return;
    }
    looking = true;
    error = '';
    try {
      const list = await banc.volumeDisks();
      if (asksForDisk(list)) {
        choice = { list, then };
      }
    } catch (e) {
      error = errorMessage(e);
    }
    looking = false;
    if (choice === null && error === '') {
      then();
    }
  }

  function onDisk() {
    const then = choice?.then;
    chosen = true;
    choice = null;
    then?.();
  }

  async function sync(project: Project, originals: boolean) {
    syncing = project.id;
    progress = null;
    try {
      await banc.syncProject(project.name, originals);
      await load();
    } catch (e) {
      error = errorMessage(e);
      await look();
    }
    syncing = null;
    onSynced();
  }

  /** The files of a timeline. A failure is shown beside them. */
  async function fetchFiles(project: Project, files: string[]) {
    syncing = project.id;
    progress = null;
    try {
      return await banc.fetchFiles(project.name, files);
    } finally {
      await look();
      syncing = null;
      onSynced();
    }
  }

  function fileActions(project: Project): FileActions {
    return {
      restore: async (path, revision, base) => {
        const kept = await banc.restoreFile(project.name, path, revision, base);
        // Its result is shown with the project.
        await sync(project, false);
        return kept;
      },
      retire: mayRetire
        ? async (path, revision, retired) => {
            await banc.retireFile(project.id, path, revision, retired);
            await load();
          }
        : null,
    };
  }

  async function open(project: Project, closeProject: boolean, freed: FreedChoice | null = null) {
    freedChoice = freed;
    opening = project.id;
    openingState = null;
    opened = null;
    error = '';
    try {
      const result = await banc.openProject(project.name, closeProject, freed);
      opened = { project: project.id, result };
    } catch (e) {
      error = errorMessage(e);
    }
    opening = null;
    await Promise.all([look(), lookForPeople()]);
    onSynced();
  }

  onMount(() => {
    let stop: (() => void) | undefined;
    let stopOpening: (() => void) | undefined;
    void listen<OpenProgress>('banc-open', (event) => (openingState = event.payload)).then(
      (unlisten) => (stopOpening = unlisten),
    );
    void listen<SyncProgress>('banc-sync', (event) => (progress = event.payload)).then(
      (unlisten) => (stop = unlisten),
    );
    void load();
    const timer = setInterval(look, LOOK_EVERY_MS);
    // While Resolve is closed, only when the person comes back to the window.
    const people = setInterval(() => {
      if (resolveOpen) {
        void lookForPeople();
      }
    }, PRESENCE_EVERY_MS);
    window.addEventListener('focus', lookForPeople);
    return () => {
      clearInterval(timer);
      clearInterval(people);
      window.removeEventListener('focus', lookForPeople);
      stop?.();
      stopOpening?.();
    };
  });
</script>

{#snippet synchronization(project: Project)}
  {@const last = states[project.name]}
  {@const report = last?.report}
  {#if syncing === project.id}
    <p aria-live="polite">
      {progress ? t('projects.progress', { ...progress }) : t('projects.syncing')}
    </p>
  {:else if last}
    {#if last.failed}
      <p role="alert">
        {t('projects.sync_failed', {
          when: relativeTime(last.failed.at, now),
          reason: reason(last.failed.code),
        })}
      </p>
    {/if}
    {#each last.conflicts as conflict, index (index)}
      <p role="alert">
        {t('projects.conflict', { path: conflict.path, kept: conflict.kept_as })}
      </p>
    {/each}
  {/if}
  {#if syncing !== project.id && report}
    <p>
      {t('projects.last_sync', { when: relativeTime(last.at, now) })}
      {t('projects.done', { published: report.published, received: report.received })}
      <br /><small>{t('projects.folder', { folder: report.folder })}</small>
    </p>
    {#if report.on_demand > 0 && project.archived_at == null}
      <button onclick={() => sync(project, true)} disabled={busy}>
        {t('projects.originals', {
          files: report.on_demand,
          size: fileSize(report.on_demand_bytes),
        })}
      </button>
    {/if}
    {#each report.issues as issue (issue.path)}
      <p role="alert">{t(`projects.issue.${issue.kind}`, { path: issue.path })}</p>
    {/each}
  {/if}
{/snippet}

{#snippet room(project: Project)}
  <Space
    {banc}
    project={project.name}
    {now}
    old={project.archived_at == null && isOld(space, project.name, now)}
    progress={freeing ? progress : null}
    disabled={(busy && !freeing) || volume !== 'ready'}
    onBusy={(value) => {
      progress = null;
      freeing = value;
    }}
    onFreed={load}
  />
{/snippet}

<section>
  <h2>{t('projects.title')}</h2>
  {#if error}
    <p role="alert">
      {error}
      <button onclick={load} disabled={busy}>{t('common.retry')}</button>
    </p>
  {/if}
  {#if choice}
    <DiskChoice {banc} list={choice.list} onReady={onDisk} onCancel={() => (choice = null)} />
  {/if}
  {#if isLow(space) && space}
    <p role="alert">
      {t('free.low', { free: fileSize(space.available), total: fileSize(space.total) })}
    </p>
  {/if}
  {#if projects !== null && active.length === 0}<p>{t('projects.empty')}</p>{/if}
  <ul>
    {#each active as project (project.id)}
      {@const last = states[project.name]}
      <li>
        <strong>{project.title ?? project.name}</strong>
        <small>
          {t('projects.content', { files: project.files, size: fileSize(project.bytes) })}
        </small>
        {#if project.title}
          <br /><small>{t('projects.first_name', { name: project.name })}</small>
        {/if}
        {#each whoIsIn(present, project.id, me) as who (who.key)}
          <p>{t(who.key, who.values)}</p>
        {/each}
        <button onclick={() => withDisk(() => open(project, false))} disabled={busy}>
          {t('open.action')}
        </button>
        <button class="ghost" onclick={() => withDisk(() => sync(project, false))} disabled={busy}>
          {t('projects.sync')}
        </button>
        {#if opening === project.id}
          {@const step = openProgress(openingState)}
          <p aria-live="polite">{t(step.key, step.values)}</p>
        {:else if opened?.project === project.id}
          {@const result = opened.result}
          {#if result.state === 'opened'}
            <p aria-live="polite">{t('open.done')}</p>
            {#each openNotes(result, project.name) as note (note.key)}
              <p>{t(note.key, note.values)}</p>
            {/each}
            {#if result.refused.length > 0}
              <p>{t('open.refused')}</p>
              <ul class="settings">
                {#each result.refused as setting (setting)}
                  <li>{t(`open.setting.${setting}`)}</li>
                {/each}
              </ul>
            {/if}
          {:else}
            {@const why = openBlock(result)}
            <p role="alert">{t(why.key, why.values)}</p>
            {#if result.reason === 'files_freed'}
              <button onclick={() => open(project, false, 'fetch')} disabled={busy}>
                {t('open.fetch_freed')}
              </button>
              <button class="ghost" onclick={() => open(project, false, 'leave')} disabled={busy}>
                {t('open.leave_freed')}
              </button>
            {/if}
            {#if result.reason === 'project_open'}
              <button onclick={() => open(project, true, freedChoice)} disabled={busy}>
                {t('open.close_project')}
              </button>
            {/if}
          {/if}
        {/if}
        {@render synchronization(project)}
        <Originals
          {banc}
          project={project.name}
          disabled={busy}
          onFetch={(files) => fetchFiles(project, files)}
        />
        {#if last}<Consolidation {banc} project={project.name} {resolveOpen} />{/if}
        <Ingest {banc} project={project.name} {now} {withDisk} onPublished={load} />
        {#if last}<Rushes {banc} project={project.name} {resolveOpen} {now} />{/if}
        {#if last}
          <AskRender {banc} project={project.name} {resolveOpen} disabled={busy} />
        {/if}
        <Exports
          files={(search, retired, before) =>
            banc.projectFiles(project.id, search, retired, before)}
          renders={() => banc.renders(project.name)}
          {now}
        />
        <Files
          source={{
            files: (search, retired, before) =>
              banc.projectFiles(project.id, search, retired, before),
            history: (path, before) => banc.fileHistory(project.id, path, before),
          }}
          actions={fileActions(project)}
          {now}
          disabled={busy || volume === 'missing'}
        />
        {@render room(project)}
        <Versions {banc} project={project.name} {now} disabled={busy} />
      </li>
    {/each}
  </ul>
  {#if archived.length > 0}
    <details>
      <summary>{t('projects.archived_list', { projects: archived.length })}</summary>
      <p>{t('projects.archived_intro')}</p>
      <ul>
        {#each archived as project (project.id)}
          <li>
            <strong>{project.title ?? project.name}</strong>
            {#if project.erased}
              <p>{t('projects.erased_here')}</p>
            {:else}
              <small>
                {t('projects.content', { files: project.files, size: fileSize(project.bytes) })}
              </small>
              {#if states[project.name]}
                <p>{t('projects.archived_free')}</p>
                {@render synchronization(project)}
                {@render room(project)}
                <Versions {banc} project={project.name} {now} disabled={busy} archived />
              {/if}
              <Exports
                files={(search, retired, before) =>
                  banc.projectFiles(project.id, search, retired, before)}
                {now}
              />
              <Files
                source={{
                  files: (search, retired, before) =>
                    banc.projectFiles(project.id, search, retired, before),
                  history: (path, before) => banc.fileHistory(project.id, path, before),
                }}
                {now}
              />
            {/if}
          </li>
        {/each}
      </ul>
    </details>
  {/if}
  {#if projects && projects.length > 0}
    <Leave
      {banc}
      progress={leaving ? progress : null}
      disabled={(busy && !leaving) || volume !== 'ready'}
      onBusy={(value) => {
        progress = null;
        leaving = value;
      }}
      onDone={load}
    />
  {/if}
  <form onsubmit={create}>
    <label>
      {t('projects.name')}
      <input bind:value={name} required maxlength="100" autocomplete="off" />
    </label>
    {#if templates.length > 0}
      <label>
        {t('projects.template')}
        <select bind:value={template}>
          {#each templates as one (one.id)}
            <option value={one.id}>{one.name}</option>
          {/each}
        </select>
      </label>
    {/if}
    <button type="submit" disabled={creating || name.trim() === ''}>{t('projects.create')}</button>
  </form>
</section>

<style>
  ul {
    list-style: none;
    padding: 0;
  }
  li {
    padding: 0.5rem 0;
  }
  .settings {
    list-style: disc;
    padding-left: 1.5rem;
  }
  .settings li {
    padding: 0;
  }
  li p {
    margin: 0.4rem 0;
    overflow-wrap: anywhere;
  }
</style>
