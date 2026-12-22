<script lang="ts">
  import type { AdminProject } from '../lib/api';
  import { relativeTime } from '../lib/format';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';

  let {
    projects,
    now,
    onForget,
  }: {
    projects: AdminProject[];
    now: number;
    onForget: (project: AdminProject) => void;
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
              <td><strong>{project.name}</strong></td>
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
