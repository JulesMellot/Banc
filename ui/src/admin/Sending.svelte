<script lang="ts">
  import { t } from '../lib/i18n';
  import type { Uploads } from './uploads.svelte';

  let { uploads }: { uploads: Uploads } = $props();
</script>

{#if uploads.sending}
  {const { name, percent } = $derived(uploads.sending)}
  <div class="sending">
    <p>{t('packages.uploading', { name, percent })}</p>
    <progress max="100" value={percent} aria-label={name}></progress>
    <small>{t('packages.uploading_hint')}</small>
  </div>
{/if}

<style>
  .sending {
    display: grid;
    gap: 8px;
    max-width: 640px;
    margin: 0 0 18px;
  }
</style>
