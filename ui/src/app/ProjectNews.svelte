<!-- What goes on in a project and what went wrong, under its name. -->
<script lang="ts">
  import { openBlock, openNotes, openProgress, progressValues } from '../lib/agent';
  import type { Project } from '../lib/api';
  import { foldersOf } from '../lib/folders';
  import { reasonText } from '../lib/format';
  import { t } from '../lib/i18n';
  import { sizeWith } from '../lib/keep';
  import { fileSize } from '../lib/manifest';
  import { syncOffer, type Media } from '../lib/project';
  import { whenText } from '../lib/when';
  import type { Projects } from './projects.svelte';

  let {
    projects,
    project,
    media,
    resolveOpen,
    seen,
    onSeen,
  }: {
    projects: Projects;
    project: Project;
    media: Media | null;
    resolveOpen: boolean;
    seen: number;
    onSeen: () => void;
  } = $props();

  const archived = $derived(project.archived_at != null);
  const last = $derived(projects.states[project.name]);
  const opening = $derived(projects.isDoing('open', project));
  const syncing = $derived(projects.isDoing('sync', project));
  const result = $derived(projects.opened[project.id] ?? null);
  const failure = $derived(projects.failure[project.id] ?? '');
  const offer = $derived(archived ? null : syncOffer(last, media, resolveOpen, projects.now));
  const conflicts = $derived((last?.conflicts ?? []).filter((one) => one.at > seen));
  const issues = $derived(last?.report?.issues ?? []);
  const elsewhere = $derived(
    projects.working !== null && projects.working.project !== project.id
      ? projects.list?.find((one) => one.id === projects.working?.project)
      : undefined,
  );

  const sync = () => projects.withDisk(project, () => void projects.sync(project));
  const forget = () => delete projects.opened[project.id];
</script>

<div class="news" aria-live="polite">
  {#if opening}
    {const step = $derived(openProgress(projects.opening))}
    <p>{t(step.key, step.values)}</p>
  {:else if result?.state === 'opened'}
    {const notes = $derived(openNotes(result, project))}
    {#if notes.length === 0 && result.refused.length === 0}
      <p class="ok">{t('open.done')}</p>
    {:else}
      <div class="note">
        <p><strong>{t('open.done')}</strong></p>
        {#each notes as note (note.key)}<p>{t(note.key, note.values)}</p>{/each}
        {#if result.refused.length > 0}
          <div>
            <p>{t('open.refused')}</p>
            <ul>
              {#each result.refused as setting (setting)}
                <li>{t(`open.setting.${setting}`, { folder: foldersOf(project).exports })}</li>
              {/each}
            </ul>
          </div>
        {/if}
        <div class="actions"><button onclick={forget}>{t('common.close')}</button></div>
      </div>
    {/if}
  {:else if result}
    {const why = $derived(openBlock(result))}
    <div class="note" role="alert">
      <p>{t(why.key, why.values)}</p>
      <div class="actions">
        {#if result.reason === 'project_offloaded'}
          {#each ['proxies', 'everything'] as const as keep (keep)}
            <button onclick={() => projects.comeBack(project, keep)} disabled={projects.busy}>
              {media === null
                ? t(`keep.back.${keep}`)
                : t(`keep.back_size.${keep}`, { size: fileSize(sizeWith(media, keep)) })}
            </button>
          {/each}
        {:else if result.reason === 'files_freed'}
          <button onclick={() => projects.open(project, false, 'fetch')} disabled={projects.busy}>
            {t('open.fetch_freed')}
          </button>
          <button onclick={() => projects.open(project, false, 'leave')} disabled={projects.busy}>
            {t('open.leave_freed')}
          </button>
        {:else if result.reason === 'project_open'}
          <button
            onclick={() => projects.open(project, true, projects.freedChoice)}
            disabled={projects.busy}
          >
            {t('open.close_project')}
          </button>
        {/if}
        <button class="link" onclick={forget}>{t('common.close')}</button>
      </div>
    </div>
  {/if}

  {#if syncing}
    <p>
      {projects.progress
        ? t('projects.progress', progressValues(projects.progress))
        : t('projects.syncing')}
    </p>
  {:else if elsewhere}
    <p class="muted">
      {t('projects.busy_elsewhere', { project: elsewhere.title ?? elsewhere.name })}
    </p>
  {/if}

  {#if failure}<p role="alert">{failure}</p>{/if}

  {#if !syncing && !opening}
    {#if last?.failed}
      <p role="alert">
        {t('projects.sync_failed', {
          when: whenText(last.failed.at, projects.now),
          reason: reasonText(last.failed.code),
        })}
      </p>
    {/if}
    {#each issues as issue (issue.path)}
      <p class="warn">{t(`projects.issue.${issue.kind}`, { path: issue.path })}</p>
    {/each}
    {#if offer}
      <div class="actions">
        {#if offer.why}<p class="muted">{t(offer.why.key, offer.why.values)}</p>{/if}
        <button class="link" onclick={sync} disabled={projects.busy}>{t(offer.action)}</button>
      </div>
    {/if}
  {/if}

  {#if conflicts.length > 0}
    <div class="note">
      {#each conflicts as conflict, index (index)}
        <p class="warn">
          {t('projects.conflict', { path: conflict.path, kept: conflict.kept_as })}
        </p>
      {/each}
      <div class="actions"><button onclick={onSeen}>{t('projects.conflict_seen')}</button></div>
    </div>
  {/if}
</div>

<style>
  .news {
    display: grid;
    gap: 10px;
  }
  .news > :global(:first-child) {
    margin-top: 16px;
  }
  ul {
    margin: 4px 0 0;
    padding-left: 18px;
  }
</style>
