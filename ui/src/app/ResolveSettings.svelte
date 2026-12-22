<script lang="ts">
  import { needsPerson, type Commands, type ResolveSettings } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';

  // `wake` changes when the Banc volume may have just been created.
  let { banc, wake }: { banc: Commands; wake: number } = $props();

  let settings = $state<ResolveSettings | null>(null);
  let error = $state('');

  async function check() {
    // Without an answer there is nothing useful to say: the logs have it.
    settings = await banc.resolveSettings().catch(() => null);
  }

  async function confirm() {
    error = '';
    try {
      settings = await banc.confirmResolveSettings();
    } catch (e) {
      error = errorMessage(e);
    }
  }

  // The person comes back from Resolve: the message may be out of date.
  function onfocus() {
    if (needsPerson(settings)) {
      void check();
    }
  }

  $effect(() => {
    void wake;
    void check();
  });
</script>

<svelte:window {onfocus} />

{#if settings?.state === 'resolve_open'}
  <div class="banner" aria-live="polite">
    <p>{t('resolve_settings.resolve_open')}</p>
  </div>
{:else if settings?.state === 'never_started'}
  <div class="banner" aria-live="polite">
    <p>{t('resolve_settings.never_started')}</p>
  </div>
{:else if settings?.state === 'manual'}
  <section>
    <h2>{t('resolve_settings.title')}</h2>
    <p>
      {settings.reason === 'conflict'
        ? t('resolve_settings.conflict', { mapped: settings.mapped })
        : t('resolve_settings.manual')}
    </p>
    <ol>
      <li>
        {t('resolve_settings.step_storage', { root: settings.root, mapped: settings.mapped })}
      </li>
      <li>{t('resolve_settings.step_scripting')}</li>
      <li>{t('resolve_settings.step_restart')}</li>
    </ol>
    {#if error}<p role="alert">{error}</p>{/if}
    <button onclick={confirm}>{t('resolve_settings.done')}</button>
  </section>
{/if}
