<!-- How to add the shared library in Resolve, by hand. -->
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
    <button class="link" onclick={load}>{t('common.retry')}</button>
  </p>
{:else if values}
  <table>
    <tbody>
      {#each fields as field (field)}
        <tr>
          <th scope="row">{t(`library.value.${field}`)}</th>
          <td><code translate="no">{values[field]}</code></td>
          <td class="n">
            <button
              class="link"
              aria-label="{t('common.copy')} : {t(`library.value.${field}`)}"
              onclick={() => copy(field, values![field])}
            >
              {copied === field ? t('common.copied') : t('common.copy')}
            </button>
          </td>
        </tr>
      {/each}
    </tbody>
  </table>
{:else}
  <p class="muted">{t('common.loading')}</p>
{/if}

<style>
  ol {
    display: grid;
    gap: 4px;
    margin: 0 0 10px;
    padding-left: 20px;
  }
  table {
    max-width: 480px;
    margin-bottom: 8px;
  }
  th {
    padding-block: 9px;
  }
</style>
