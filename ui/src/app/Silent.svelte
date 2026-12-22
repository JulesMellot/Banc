<script lang="ts">
  import type { Commands, Silence } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';

  let {
    banc,
    state: silence,
    onRestarted,
  }: {
    banc: Commands;
    state: Exclude<Silence, 'missing'>;
    onRestarted: () => void;
  } = $props();

  let busy = $state(false);
  let error = $state('');

  async function restart() {
    busy = true;
    error = '';
    try {
      await banc.installAgent();
      onRestarted();
    } catch (e) {
      error = errorMessage(e);
    }
    busy = false;
  }
</script>

<section aria-live="polite">
  <h2>{t(`service.${silence}`)}</h2>
  <p>{t(`service.${silence}_detail`)}</p>
  {#if error}<p role="alert">{error}</p>{/if}
  {#if silence === 'stopped'}
    <button onclick={restart} disabled={busy}>{t('update.restart')}</button>
  {/if}
</section>
