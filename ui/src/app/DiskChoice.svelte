<!-- Where the files of the projects go. Asked once per workstation. -->
<script lang="ts">
  import { untrack } from 'svelte';

  import type { Commands, DiskList } from '../lib/agent';
  import { CommandError } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';

  let {
    banc,
    list,
    onReady,
    onCancel,
  }: { banc: Commands; list: DiskList; onReady: () => void; onCancel?: () => void } = $props();

  let shown = $state(untrack(() => list));
  let disk = $state(untrack(() => list.preferred ?? list.disks[0]?.id ?? ''));
  let creating = $state(false);
  let error = $state('');

  async function confirm(event: SubmitEvent) {
    event.preventDefault();
    creating = true;
    error = '';
    try {
      await banc.prepareVolume(disk);
      onReady();
    } catch (e) {
      error = errorMessage(e);
      if (e instanceof CommandError && e.code === 'volume_unknown_disk') {
        // Unplugged meanwhile.
        shown = await banc.volumeDisks().catch(() => shown);
        disk = shown.preferred ?? '';
      }
    }
    creating = false;
  }
</script>

<form onsubmit={confirm}>
  <fieldset disabled={creating}>
    <legend>{t('volume.choose')}</legend>
    {#each shown.disks as one (one.id)}
      <label class="check">
        <input type="radio" name="disk" value={one.id} bind:group={disk} />
        {t(one.internal ? 'volume.disk' : 'volume.disk_external', {
          name: one.name,
          free: fileSize(one.free),
          total: fileSize(one.total),
        })}
      </label>
    {/each}
    <p class="muted">{t('volume.once')}</p>
    <div class="actions">
      <button type="submit" disabled={disk === ''} aria-busy={creating}>
        {creating ? t('volume.creating') : t('volume.confirm')}
      </button>
      {#if onCancel}
        <button type="button" class="link" onclick={onCancel}>{t('volume.cancel')}</button>
      {/if}
    </div>
  </fieldset>
  {#if error}<p role="alert">{error}</p>{/if}
</form>

<style>
  form {
    max-width: 560px;
  }
</style>
