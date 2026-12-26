<!-- The files of a project: its folders, the space they take here, and what a
     person can do with one of them. -->
<script lang="ts">
  import { isOld, type Commands } from '../lib/agent';
  import type { Project } from '../lib/api';
  import Files, { type FileActions } from '../lib/Files.svelte';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import { folders, type Media } from '../lib/project';
  import { whenText } from '../lib/when';
  import Fold from './Fold.svelte';
  import Imports from './Imports.svelte';
  import type { Projects } from './projects.svelte';
  import Space from './Space.svelte';

  let {
    banc,
    projects,
    project,
    media,
    mayRetire,
    shown,
  }: {
    banc: Commands;
    projects: Projects;
    project: Project;
    media: Media | null;
    mayRetire: boolean;
    shown: boolean;
  } = $props();

  const archived = $derived(project.archived_at != null);
  const last = $derived(projects.states[project.name]);
  const report = $derived(last?.report ?? null);
  const rows = $derived(media === null ? [] : folders(media));

  function fileActions(): FileActions {
    return {
      restore: async (path, revision, base) => {
        const kept = await banc.restoreFile(project.name, path, revision, base);
        // Its result is shown with the project.
        await projects.sync(project, false);
        return kept;
      },
      retire: mayRetire
        ? async (path, revision, retired) => {
            await banc.retireFile(project.id, path, revision, retired);
            await projects.load();
          }
        : null,
    };
  }
</script>

{#if rows.length > 0}
  <table>
    <thead>
      <tr>
        <th>{t('media.folder')}</th>
        <th class="n">{t('media.files')}</th>
        <th class="n">{t('media.size')}</th>
        <th class="n">{t('media.on_station')}</th>
      </tr>
    </thead>
    <tbody>
      {#each rows as row (row.name)}
        <tr>
          <td><strong>{row.name || t('media.root')}</strong></td>
          <td class="n">{row.files}</td>
          <td class="n">{fileSize(row.bytes)}</td>
          <td class="n muted">{fileSize(row.here)}</td>
        </tr>
      {/each}
    </tbody>
  </table>
{:else if media !== null}
  <p class="muted">{t(archived ? 'history.none' : 'media.empty')}</p>
{/if}

<div class="stack about">
  {#if report && last}
    <p class="muted">
      {t('projects.done', {
        when: whenText(last.at, projects.now),
        published: report.published,
        received: report.received,
      })}
      <br />{t('projects.folder', { folder: report.folder })}
      {#if project.title}<br />{t('projects.first_name', { name: project.name })}{/if}
    </p>
  {:else if project.title}
    <p class="muted">{t('projects.first_name', { name: project.name })}</p>
  {/if}
  {#if report && report.on_demand > 0 && !archived}
    <div class="actions">
      <button onclick={() => projects.sync(project, true)} disabled={projects.busy}>
        {t('projects.originals')}
      </button>
      <span class="muted">
        {t('projects.originals_detail', {
          files: report.on_demand,
          size: fileSize(report.on_demand_bytes),
        })}
      </span>
    </div>
  {/if}
  {#if last || !archived}
    <Space
      {banc}
      project={project.name}
      layout={project.layout ?? 'classic'}
      now={projects.now}
      old={!archived && isOld(projects.space, project.name, projects.now)}
      progress={projects.isDoing('free', project) ? projects.progress : null}
      disabled={(projects.busy && !projects.isDoing('free', project)) ||
        projects.volume !== 'ready'}
      onBusy={(busy) => projects.setBusy('free', project, busy)}
      onFreed={async () => {
        await projects.load();
        await projects.lookAtMedia(project);
      }}
    />
  {/if}
</div>

{#if last && !archived}
  <Fold title={t('consolidation.title')}>
    <Imports {banc} {projects} {project} part="rest" />
  </Fold>
{/if}
<Fold title={t('history.title')}>
  <Files
    source={{
      files: (search, retired, before) => banc.projectFiles(project.id, search, retired, before),
      history: (path, before) => banc.fileHistory(project.id, path, before),
    }}
    actions={archived ? null : fileActions()}
    now={projects.now}
    disabled={projects.busy || projects.volume === 'missing'}
    {shown}
  />
</Fold>

<style>
  .about {
    margin: 16px 0 20px;
  }
</style>
