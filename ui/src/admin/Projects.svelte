<script lang="ts">
  import { api, type AdminProject } from '../lib/api';
  import Exports from '../lib/Exports.svelte';
  import Files from '../lib/Files.svelte';
  import { relativeTime } from '../lib/format';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';

  let {
    projects,
    now,
    onForget,
    onRename,
  }: {
    projects: AdminProject[];
    now: number;
    onForget: (project: AdminProject) => void;
    onRename: (project: AdminProject) => void;
  } = $props();
</script>

<section class="flush">
  {#if projects.length === 0}
    <p class="empty">{t('projects.admin_empty')}</p>
  {:else}
    <div class="scroll">
      <table>
        <thead>
          <tr>
            <th>{t('projects.column.name')}</th>
            <th>{t('projects.column.files')}</th>
            <th>{t('projects.column.size')}</th>
            <th>{t('projects.column.depot')}</th>
            <th>{t('projects.column.resolve')}</th>
            <th>{t('projects.column.created')}</th>
          </tr>
        </thead>
        <tbody>
          {#each projects as project (project.id)}
            <tr>
              <td>
                <strong>{project.title ?? project.name}</strong>
                <button class="ghost small" onclick={() => onRename(project)}>
                  {t('projects.rename')}
                </button>
                {#if project.title}
                  <br /><small>{t('projects.first_name', { name: project.name })}</small>
                {/if}
                <Exports
                  files={(search, retired, before) =>
                    api.projectFiles(project.id, search, retired, before)}
                  {now}
                />
                <Files
                  source={{
                    files: (search, retired, before) =>
                      api.projectFiles(project.id, search, retired, before),
                    history: (path, before) => api.fileHistory(project.id, path, before),
                  }}
                  {now}
                />
              </td>
              <td>{project.files}</td>
              <td>{fileSize(project.bytes)}</td>
              <td>
                <span class="pill" class:ok={project.at_depot === project.files}>
                  {project.at_depot} / {project.files}
                </span>
              </td>
              <td>
                {#if project.resolve}
                  {project.resolve}
                  <button class="ghost small" onclick={() => onForget(project)}>
                    {t('projects.forget')}
                  </button>
                {:else}
                  {t('projects.never_opened')}
                {/if}
              </td>
              <td>{relativeTime(project.created_at, now)}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</section>

<style>
  .flush {
    padding: 0;
    overflow: hidden;
  }
  .scroll {
    overflow-x: auto;
  }
</style>
