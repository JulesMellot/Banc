<!-- The archived projects: still read, never added to. -->
<script lang="ts">
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import type { Projects } from './projects.svelte';

  let {
    projects,
    onOpen,
    onErase,
  }: {
    projects: Projects;
    onOpen: (id: number) => void;
    /** For who holds the admin key. */
    onErase: (() => void) | null;
  } = $props();
</script>

<div class="head">
  <div>
    <h1>{t('window.archives')}</h1>
    <p>{t('projects.archived_intro')}</p>
  </div>
</div>
<table>
  <tbody>
    {#each projects.archived as project (project.id)}
      <tr>
        <td><strong>{project.title ?? project.name}</strong></td>
        <td class="muted">
          {project.erased
            ? t('projects.erased_short')
            : t('projects.size', { files: project.files, size: fileSize(project.bytes) })}
        </td>
        <td class="n">
          <button class="link" onclick={() => onOpen(project.id)}>
            {t('projects.open_archive')}
          </button>
        </td>
      </tr>
    {/each}
  </tbody>
</table>
{#if onErase}
  <button class="link" onclick={onErase}>{t('erase.action')}</button>
{/if}

<style>
  table {
    margin: 18px 0 16px;
  }
</style>
