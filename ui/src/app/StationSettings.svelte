<!-- What Banc needs in Resolve's preferences. -->
<script lang="ts">
  import { t } from '../lib/i18n';
  import Row from './Row.svelte';
  import type { Settings } from './station.svelte';

  let { settings }: { settings: Settings } = $props();

  const value = $derived(settings.value);
</script>

<Row title={t('workstation.settings')}>
  {#if value === null}
    <p class="muted">{t('resolve_settings.unknown')}</p>
  {:else if value.state === 'ready' || value.state === 'confirmed'}
    <p>{t('resolve_settings.ready')}</p>
  {:else if value.state === 'volume_missing' || value.state === 'resolve_missing'}
    <p class="muted">{t('resolve_settings.later')}</p>
  {:else if value.state === 'manual'}
    <p class="warn">{t('resolve_settings.title')}</p>
    <p>
      {value.reason === 'conflict'
        ? t('resolve_settings.conflict', { mapped: value.mapped })
        : t('resolve_settings.manual')}
    </p>
    <ol>
      <li>{t('resolve_settings.step_storage', { root: value.root, mapped: value.mapped })}</li>
      <li>{t('resolve_settings.step_scripting')}</li>
      <li>{t('resolve_settings.step_restart')}</li>
    </ol>
  {:else}
    <p class="warn">{t(`resolve_settings.${value.state}`)}</p>
  {/if}
  {#if settings.error}<p role="alert">{settings.error}</p>{/if}
  {#snippet action()}
    {#if value?.state === 'manual'}
      <button onclick={settings.confirm}>{t('resolve_settings.done')}</button>
    {/if}
  {/snippet}
</Row>

<style>
  ol {
    display: grid;
    gap: 4px;
    margin: 0;
    padding-left: 20px;
  }
</style>
