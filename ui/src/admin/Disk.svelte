<!-- The room left on a machine. -->
<script lang="ts">
  import type { MachineSafety } from '../lib/api';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';

  let { state }: { state: MachineSafety | undefined } = $props();

  const storage = $derived(state?.storage);
</script>

{#if storage?.missing}
  <span class="warn">{t('space.missing')}</span>
{:else if storage}
  <span class={state?.low ? 'warn' : 'muted'}>
    {t('space.free', { free: fileSize(storage.available), total: fileSize(storage.total) })}
  </span>
{/if}
