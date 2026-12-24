<!-- The service is installed but does not answer. Most often it comes back. -->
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

<div class="stack" aria-live="polite">
  <h1>{t(`service.${silence}`)}</h1>
  <p class="muted">{t(`service.${silence}_detail`)}</p>
  {#if error}<p role="alert">{error}</p>{/if}
  {#if silence === 'stopped'}
    <button class="primary" onclick={restart} disabled={busy} aria-busy={busy}>
      {t('update.restart')}
    </button>
  {/if}
</div>

<style>
  button {
    margin-top: 8px;
  }
</style>
