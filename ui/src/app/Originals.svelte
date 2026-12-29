<!-- The files of the timeline open in Resolve that are not here. Looks as soon
     as it is shown, and fetches exactly what it showed. -->
<script lang="ts">
  import { onMount } from 'svelte';

  import { notReceived, originalsBlock, originalsLeft } from '../lib/agent';
  import type { Commands, OriginalsAnswer, SyncReport } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import Listing from './Listing.svelte';

  let {
    banc,
    project,
    disabled,
    onFetch,
    onClose,
  }: {
    banc: Commands;
    project: string;
    disabled: boolean;
    onFetch: (files: string[]) => Promise<SyncReport>;
    onClose: () => void;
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

  onMount(look);
</script>

<div class="note" aria-live="polite">
  {#if looking}<p>{t('originals.looking')}</p>{/if}
  {#if block}<p role="alert">{t(block.key, block.values)}</p>{/if}
  {#if error}<p role="alert">{error}</p>{/if}
  {#if found}
    {const { files, bytes, here, available, fits } = $derived(found.plan)}
    <p><strong>{t('originals.title', { timeline: found.timeline })}</strong></p>
    {#if missing?.length === 0}
      <p class="ok">{t('originals.done')}</p>
    {:else if files.length === 0}
      <p>{t('originals.all_here', { here })}</p>
    {:else}
      <p>
        {t('originals.found', {
          files: files.length,
          size: fileSize(bytes),
          here,
          available: fileSize(available),
        })}
      </p>
      {#if missing}<Listing text="originals.not_received" names={missing} />{/if}
      {#if !fits}<p role="alert">{t('originals.no_space')}</p>{/if}
    {/if}
    {#each originalsLeft(found) as left (left.key)}
      <Listing text={left.key} names={left.names} n={Number(left.values?.n)} />
    {/each}
  {/if}
  <div class="actions">
    {#if found && found.plan.files.length > 0 && found.plan.fits && missing?.length !== 0}
      <!-- Goes on where it was cut: what is here is not fetched again. -->
      <button
        onclick={() => fetchFiles(found.plan.files)}
        disabled={disabled || fetching}
        aria-busy={fetching}
      >
        {#if fetching}
          {t('originals.fetching')}
        {:else if tried}
          {t('originals.resume')}
        {:else}
          {t('originals.fetch', { size: fileSize(found.plan.bytes) })}
        {/if}
      </button>
    {/if}
    {#if !fetching}
      <button class="link" onclick={onClose}>{t('originals.close')}</button>
    {/if}
  </div>
</div>
