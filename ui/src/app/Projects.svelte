<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { onMount } from 'svelte';

  import type { Commands, SyncProgress, SyncReport } from '../lib/agent';
  import type { Project } from '../lib/api';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';

  let { banc, onSynced }: { banc: Commands; onSynced: () => void } = $props();

  let projects = $state<Project[] | null>(null);
  let name = $state('');
  let error = $state('');
  let creating = $state(false);
  let syncing = $state<number | null>(null);
  let progress = $state<SyncProgress | null>(null);
  let reports = $state<Record<number, SyncReport>>({});

  async function load() {
    try {
      projects = await banc.projects();
      error = '';
    } catch (e) {
      error = errorMessage(e);
    }
  }

  async function create(event: SubmitEvent) {
    event.preventDefault();
    creating = true;
    try {
      await banc.createProject(name.trim());
      name = '';
      await load();
    } catch (e) {
      error = errorMessage(e);
    }
    creating = false;
  }

  async function sync(project: Project, originals: boolean) {
    syncing = project.id;
    progress = null;
    try {
      reports[project.id] = await banc.syncProject(project.name, originals);
      await load();
    } catch (e) {
      error = errorMessage(e);
    }
    syncing = null;
    onSynced();
  }

  onMount(() => {
    let stop: (() => void) | undefined;
    void listen<SyncProgress>('banc-sync', (event) => (progress = event.payload)).then(
      (unlisten) => (stop = unlisten),
    );
    void load();
    return () => stop?.();
  });
</script>

<section>
  <h2>{t('projects.title')}</h2>
  {#if error}
    <p role="alert">
      {error}
      <button onclick={load} disabled={syncing !== null}>{t('common.retry')}</button>
    </p>
  {/if}
  {#if projects?.length === 0}<p>{t('projects.empty')}</p>{/if}
  <ul>
    {#each projects ?? [] as project (project.id)}
      {@const report = reports[project.id]}
      <li>
        <strong>{project.name}</strong>
        <small>
          {t('projects.content', { files: project.files, size: fileSize(project.bytes) })}
        </small>
        <button onclick={() => sync(project, false)} disabled={syncing !== null}>
          {t('projects.sync')}
        </button>
        {#if syncing === project.id}
          <p aria-live="polite">
            {progress ? t('projects.progress', { ...progress }) : t('projects.syncing')}
          </p>
        {:else if report}
          <p>
            {t('projects.done', { published: report.published, received: report.received })}
            <br /><small>{t('projects.folder', { folder: report.folder })}</small>
          </p>
          {#if report.on_demand > 0}
            <button onclick={() => sync(project, true)} disabled={syncing !== null}>
              {t('projects.originals', {
                files: report.on_demand,
                size: fileSize(report.on_demand_bytes),
              })}
            </button>
          {/if}
          {#each report.conflicts as conflict (conflict.kept_as)}
            <p role="alert">
              {t('projects.conflict', { path: conflict.path, kept: conflict.kept_as })}
            </p>
          {/each}
          {#each report.issues as issue (issue.path)}
            <p role="alert">{t(`projects.issue.${issue.kind}`, { path: issue.path })}</p>
          {/each}
        {/if}
      </li>
    {/each}
  </ul>
  <form onsubmit={create}>
    <label>
      {t('projects.name')}
      <input bind:value={name} required maxlength="100" autocomplete="off" />
    </label>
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
  li p {
    margin: 0.4rem 0;
    overflow-wrap: anywhere;
  }
</style>
