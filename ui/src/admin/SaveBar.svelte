<!-- Saves what a page edits. It waits on Logiciels, until someone signs it. -->
<script lang="ts">
  import { t } from '../lib/i18n';
  import { hrefOf } from '../lib/routes';
  import type { Editing } from './editing.svelte';

  let { editing, disabled = false }: { editing: Editing<unknown>; disabled?: boolean } = $props();
</script>

<div class={['actions bar', { held: editing.touched }]}>
  <button
    type="submit"
    class="primary"
    disabled={disabled || editing.saving || !editing.touched}
    aria-busy={editing.saving}
  >
    {t(editing.saving ? 'common.saving' : 'common.save')}
  </button>
  <p aria-live="polite">
    {#if editing.touched}
      <span class="warn">{t('packages.dirty')}</span>
    {:else if editing.saved}
      {t('software.saved')}
      <a href={hrefOf({ page: 'software' })}>{t('software.go_publish')}</a>
    {/if}
  </p>
</div>

<style>
  .bar {
    padding: 14px 0;
  }
  /* In sight as long as something is not saved. */
  .held {
    position: sticky;
    bottom: 0;
    background: var(--bg);
  }
</style>
