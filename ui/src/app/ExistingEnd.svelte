<!-- How a project begun without Banc ended up, and what is left to do. -->
<script lang="ts">
  import type { Snippet } from 'svelte';

  import { handLines, isWhole, leftLines } from '../lib/existing';
  import { t } from '../lib/i18n';
  import type { Existing } from './existing.svelte';
  import Listing from './Listing.svelte';

  let {
    existing,
    busy,
    onSee,
    children,
  }: {
    existing: Existing;
    busy: boolean;
    /** `null`: the list does not have the project yet. */
    onSee: (() => void) | null;
    children: Snippet;
  } = $props();

  const report = $derived(existing.report!);
  const whole = $derived(isWhole(report) || existing.stage === 'finished');
  const again = $derived(leftLines([...report.missing, ...report.again]));
  const left = $derived(leftLines(report.left));
  const hand = $derived(handLines(report));
</script>

{#snippet see(primary: boolean)}
  {#if onSee}
    <button class={primary ? 'primary' : ''} onclick={onSee}>{t('existing.see_project')}</button>
  {/if}
{/snippet}

<div class="head">
  <div>
    <h1>{t(whole ? 'existing.end' : 'existing.end_partial', { project: existing.name })}</h1>
    <p>{t('existing.end_summary', { files: report.files, clips: report.clips })}</p>
  </div>
  {#if whole}
    {@render see(true)}
  {:else}
    <button class="primary" onclick={() => existing.run({ step: 'continue' })} disabled={busy}>
      {t('existing.resume')}
    </button>
  {/if}
</div>

<div class="stack body">
  {@render children()}
  {#if !whole}
    {#if report.waiting > 0}
      <p class="warn">{t(`existing.waiting.${report.replace}`, { n: report.waiting })}</p>
    {/if}
    {#each again as line (line.key)}<Listing text={line.key} names={line.names} />{/each}
    {#if !report.version}<p class="warn">{t('existing.no_version')}</p>{/if}
    <div class="actions">
      {#if report.missing.length > 0}
        <button onclick={() => existing.run({ step: 'look', search: null })} disabled={busy}>
          {t('existing.search_again')}
        </button>
      {/if}
      {@render see(false)}
      <button class="link" onclick={() => existing.run({ step: 'done' })} disabled={busy}>
        {t('existing.done')}
      </button>
    </div>
  {/if}
</div>

{#if left.length > 0 || report.proxies_left > 0}
  <div class="part"><h2>{t('existing.not_copied')}</h2></div>
  <div class="stack">
    {#each left as line (line.key)}<Listing text={line.key} names={line.names} />{/each}
    {#if report.proxies_left > 0}
      <p>{t('existing.proxies_left', { n: report.proxies_left })}</p>
    {/if}
  </div>
{/if}

{#if hand.length > 0}
  <div class="part"><h2>{t('existing.by_hand')}</h2></div>
  <div class="stack">
    {#each hand as line (line.key)}<Listing text={line.key} names={line.names} />{/each}
  </div>
{/if}

{#if report.duplicate !== null}
  <p class="body">{t('existing.duplicate', { name: report.duplicate })}</p>
{/if}

<style>
  .body {
    margin-top: 20px;
  }
</style>
