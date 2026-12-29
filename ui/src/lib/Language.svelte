<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { inWindow } from './agent';
  import { t } from './i18n';
  import { locale, useLanguage } from './i18n/current.svelte';
  import { keepLanguage, LANGUAGES, languageName, type Language } from './language';

  let failed = $state(false);
  let busy = $state(false);
  async function choose(language: Language) {
    useLanguage(language);
    if (!inWindow()) return keepLanguage(language);
    failed = false;
    busy = true;
    try {
      await invoke('save_language', { language });
    } catch {
      failed = true;
    } finally {
      busy = false;
    }
  }
</script>

<select aria-label={t('language.label')} bind:value={locale, choose} disabled={busy}>
  {#each LANGUAGES as code (code)}
    <option lang={code} value={code}>{languageName(code)}</option>
  {/each}
</select>
{#if failed}<p role="alert">{t('language.failed')}</p>{/if}

<style>
  select {
    width: auto;
    font-size: 13px;
    padding: 3px 32px 3px 8px;
    justify-self: start;
  }
</style>
