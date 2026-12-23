<script lang="ts">
  import { notReceived, originalsBlock, originalsLeft } from '../lib/agent';
  import type { Commands, OriginalsAnswer, SyncReport } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';

  /** Names shown for each reason. */
  const MAX_NAMES = 10;

  let {
    banc,
    project,
    disabled,
    onFetch,
  }: {
    banc: Commands;
    project: string;
    disabled: boolean;
    onFetch: (files: string[]) => Promise<SyncReport>;
  } = $props();

  let answer = $state<OriginalsAnswer | null>(null);
  let looking = $state(false);
  let fetching = $state(false);
  let error = $state('');
  /** What did not arrive, once the files were fetched. */
  let missing = $state<string[] | null>(null);

  const found = $derived(answer?.state === 'found' ? answer : null);
  const block = $derived(answer?.state === 'blocked' ? originalsBlock(answer) : null);
  const tried = $derived(missing !== null || error !== '');

  async function look() {
    looking = true;
    answer = null;
    missing = null;
    error = '';
    try {
      answer = await banc.originals(project);
    } catch (e) {
      error = errorMessage(e);
    }
    looking = false;
  }

  async function fetchFiles(files: string[]) {
    fetching = true;
    missing = null;
    error = '';
    try {
      missing = notReceived(files, await onFetch(files));
    } catch (e) {
      error = errorMessage(e);
    }
    fetching = false;
  }
</script>

{#snippet list(names: string[])}
  <ul>
    {#each names.slice(0, MAX_NAMES) as name, index (index)}<li>{name}</li>{/each}
  </ul>
  {#if names.length > MAX_NAMES}
    <p>{t('originals.more', { n: names.length - MAX_NAMES })}</p>
  {/if}
{/snippet}

<button class="ghost" onclick={look} disabled={disabled || looking || fetching}>
  {t('originals.action')}
</button>
{#if looking}<p aria-live="polite">{t('originals.looking')}</p>{/if}
{#if block}<p role="alert">{t(block.key, block.values)}</p>{/if}
{#if error}<p role="alert">{error}</p>{/if}
{#if found}
  {@const { files, bytes, here, available, fits } = found.plan}
  {@const { timeline } = found}
  {#if missing?.length === 0}
    <p role="status">{t('originals.done', { timeline })}</p>
  {:else if files.length === 0}
    <p role="status">{t('originals.all_here', { timeline, here })}</p>
  {:else}
    <p aria-live="polite">
      {t('originals.found', {
        timeline,
        files: files.length,
        size: fileSize(bytes),
        here,
        available: fileSize(available),
      })}
    </p>
    {#if missing}
      <p role="alert">{t('originals.not_received', { n: missing.length })}</p>
      {@render list(missing)}
    {/if}
    {#if fits}
      <!-- Goes on where it was cut: what is here is not fetched again. -->
      <button onclick={() => fetchFiles(files)} disabled={disabled || fetching}>
        {tried
          ? t('originals.resume')
          : t('originals.fetch', { files: files.length, size: fileSize(bytes) })}
      </button>
    {:else}
      <p role="alert">{t('originals.no_space')}</p>
    {/if}
  {/if}
  {#each originalsLeft(found) as left (left.key)}
    <p>{t(left.key, left.values)}</p>
    {@render list(left.names)}
  {/each}
{/if}

<style>
  p,
  ul {
    margin: 0.4rem 0;
    overflow-wrap: anywhere;
  }
</style>
