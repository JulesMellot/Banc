<!-- The files of a project: its folders, the space they take here, and what a
     person can do with one of them. -->
<script lang="ts">
  import type { Commands } from '../lib/agent';
  import type { Project } from '../lib/api';
  import Files, { type FileActions } from '../lib/Files.svelte';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import { folders, type Media } from '../lib/project';
  import { whenText } from '../lib/when';
  import Fold from './Fold.svelte';
  import Imports from './Imports.svelte';
  import type { Projects } from './projects.svelte';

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
        await projects.sync(project);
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
