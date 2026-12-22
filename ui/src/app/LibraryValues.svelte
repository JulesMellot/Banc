<script lang="ts">
  import { onMount } from 'svelte';

  import type { Commands, LibraryValues } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';

  let { banc }: { banc: Commands } = $props();

  const fields = ['name', 'address', 'user', 'password'] as const;

  // Asked when the person needs them, and forgotten with this component.
  let values = $state<LibraryValues | null>(null);
  let copied = $state('');
  let error = $state('');

  async function load() {
    error = '';
    try {
      values = await banc.libraryValues();
    } catch (e) {
      error = errorMessage(e);
    }
  }

  async function copy(field: string, text: string) {
    await navigator.clipboard.writeText(text);
    copied = field;
  }

  onMount(load);
</script>

<ol>
  <li>{t('library.step_open')}</li>
  <li>{t('library.step_add')}</li>
  <li>{t('library.step_paste')}</li>
</ol>
{#if error}
  <p role="alert">
    {error}
    <button onclick={load}>{t('common.retry')}</button>
  </p>
{:else if values}
  <dl>
    {#each fields as field (field)}
      <dt>{t(`library.value.${field}`)}</dt>
      <dd>
        <code translate="no">{values[field]}</code>
        <button
          class="small"
          aria-label="{t('common.copy')} : {t(`library.value.${field}`)}"
          onclick={() => copy(field, values![field])}
        >
          {copied === field ? t('common.copied') : t('common.copy')}
        </button>
      </dd>
    {/each}
  </dl>
{:else}
  <p>{t('common.loading')}</p>
{/if}

<style>
  dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    align-items: center;
    gap: 0.5rem 1rem;
  }
  dd {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    margin: 0;
    min-width: 0;
  }
  code {
    overflow-wrap: anywhere;
  }
</style>
