<!-- The first launch: Banc needs its service. -->
<script lang="ts">
  import type { Commands } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';

  let { banc, onInstalled }: { banc: Commands; onInstalled: () => void } = $props();

  let busy = $state(false);
  let error = $state('');

  async function install() {
    busy = true;
    error = '';
    try {
      await banc.installAgent();
      onInstalled();
    } catch (e) {
      error = errorMessage(e);
    }
    busy = false;
  }
</script>

<div class="stack">
  <h1>{t('install.title')}</h1>
  <p class="muted">{t('install.intro')}</p>
  {#if error}<p role="alert">{error}</p>{/if}
  <button class="primary" onclick={install} disabled={busy} aria-busy={busy}>
    {busy ? t('install.busy') : t('install.submit')}
  </button>
</div>

<style>
  button {
    margin-top: 8px;
  }
</style>
