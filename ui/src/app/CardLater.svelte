<!-- For a slow connection: the rushes of the next cards wait for a click. -->
<script lang="ts">
  import { t } from '../lib/i18n';
  import type { CardDesk } from './desk.svelte';

  let { desk }: { desk: CardDesk } = $props();
</script>

<label class="check">
  <input
    type="checkbox"
    checked={desk.later}
    onchange={(event) => desk.setLater(event.currentTarget.checked)}
    disabled={desk.busy}
  />
  {t('ingest.later')}
</label>
{#if desk.later}<p class="muted">{t('ingest.later.hint')}</p>{/if}

<style>
  label {
    margin: 8px 0;
  }
</style>
