<script lang="ts">
  import { api, type AdminProject } from '../lib/api';
  import Exports from '../lib/Exports.svelte';
  import Files from '../lib/Files.svelte';
  import { relativeTime } from '../lib/format';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import Archive from './Archive.svelte';
  import Fold from './Fold.svelte';

  let {
    projects,
    now,
    onForget,
    onRename,
    onReopen,
    attempt,
    onChanged,
  }: {
    projects: AdminProject[];
    now: number;
    onForget: (project: AdminProject) => void;
    onRename: (project: AdminProject) => void;
    onReopen: (project: AdminProject) => void;
    attempt: (action: () => Promise<void>) => Promise<boolean>;
    onChanged: () => Promise<void>;
  } = $props();

  /** The archived projects last: the others are the work of today. */
  const sorted = $derived([
    ...projects.filter((project) => project.archived_at == null),
    ...projects.filter((project) => project.archived_at != null),
  ]);

  /** The window holds the admin key, and nothing is deleted without it. */
  function erase() {
    window.location.href = 'banc://erase';
  }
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
          {#each sorted as project (project.id)}
            <tr>
              <td>
                <strong>{project.title ?? project.name}</strong>
                <button class="ghost small" onclick={() => onRename(project)}>
                  {t('projects.rename')}
                </button>
                {#if project.title}
                  <br /><small>{t('projects.first_name', { name: project.name })}</small>
                {/if}
                {#if project.erased}
                  <br /><span class="pill">{t('projects.erased')}</span>
                  <br /><small>
                    {project.erasing?.length
                      ? t('projects.erasing', { depots: project.erasing.join(', ') })
                      : t('projects.erased_hint')}
                  </small>
                {:else if project.archived_at != null}
                  <br /><span class="pill">{t('projects.archived')}</span>
                  <small>{relativeTime(project.archived_at, now)}</small>
                  <button class="ghost small" onclick={() => onReopen(project)}>
                    {t('archive.reopen')}
                  </button>
                  <button class="ghost small" onclick={erase}>{t('erase.action')}</button>
                {:else}
                  <Archive {project} {attempt} {onChanged} />
                {/if}
                {#if !project.erased}
                  <Fold title={t('renders.title')}>
                    <Exports
                      files={(search, retired, before) =>
                        api.projectFiles(project.id, search, retired, before)}
                      {now}
                    />
                  </Fold>
                  <Fold title={t('history.title')}>
                    <Files
                      source={{
                        files: (search, retired, before) =>
                          api.projectFiles(project.id, search, retired, before),
                        history: (path, before) => api.fileHistory(project.id, path, before),
                      }}
                      {now}
                    />
                  </Fold>
                {/if}
              </td>
              <td>{project.files}</td>
              <td>{fileSize(project.bytes)}</td>
              <td>
                {#if !project.erased}
                  <span class="pill" class:ok={project.at_depot === project.files}>
                    {project.at_depot} / {project.files}
                  </span>
                {/if}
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
