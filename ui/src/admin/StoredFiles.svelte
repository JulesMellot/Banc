<!-- The files that were sent, and what to do with the ones nothing uses. -->
<script lang="ts">
  import { api, type StoredFile } from '../lib/api';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import { hrefOf } from '../lib/routes';
  import { usedBy } from '../lib/software';
  import { whenText } from '../lib/when';
  import Head from './Head.svelte';
  import type { Team } from './team.svelte';
  import type { Uploads } from './uploads.svelte';

  let { team, uploads }: { team: Team; uploads: Uploads } = $props();

  let busy = $state(false);

  async function use(file: StoredFile) {
    busy = true;
    await uploads.use($state.snapshot(file));
    busy = false;
    window.location.hash = hrefOf({ page: 'software' });
  }

  async function remove(file: StoredFile) {
    if (
      await team.asking.ask(
        t('packages.delete_title', { name: file.name }),
        t('packages.delete_confirm'),
        'packages.delete_file',
        true,
      )
    ) {
      busy = true;
      await team.change(() => api.deletePackageFile(file.blake3));
      busy = false;
    }
  }
</script>

<Head
  title={t('packages.files')}
  intro={t('packages.files_help')}
  back={{ page: 'software', text: t('nav.software') }}
/>
{#if team.files.length === 0}
  <p class="muted">{t('packages.no_files')}</p>
{:else}
  <table class="lines">
    <thead>
      <tr>
        <th>{t('packages.file')}</th>
        <th class="n">{t('media.size')}</th>
        <th><span class="sr">{t('packages.use')}</span></th>
      </tr>
    </thead>
    <tbody>
      {#each team.files as file (file.blake3)}
        <tr>
          <td>
            <strong>{file.name}</strong><br />
            <small>{t('packages.sent', { when: whenText(file.uploaded_at, team.now) })}</small>
          </td>
          <td class="n muted">{fileSize(file.size)}</td>
          <td class="n">
            {#if team.manifest && usedBy(file, team.manifest)}
              <span class="muted">{t('packages.in_use')}</span>
            {:else}
              <span class="actions">
                <button class="link" onclick={() => use(file)} disabled={busy}>
                  {t('packages.use')}
                </button>
                <button class="link danger" onclick={() => remove(file)} disabled={busy}>
                  {t('packages.delete_file')}
                </button>
              </span>
            {/if}
          </td>
        </tr>
      {/each}
    </tbody>
  </table>
{/if}

<style>
  .actions {
    justify-content: flex-end;
  }
</style>
