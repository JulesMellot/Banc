<script lang="ts">
  // The disk of a machine's files, and what only this machine holds.
  import type { MachineSafety } from '../lib/api';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';

  let { state }: { state: MachineSafety | undefined } = $props();

  const storage = $derived(state?.storage);
</script>

<span class="disk">
  {#if !storage}
    <small>{t('space.unknown')}</small>
  {:else if storage.missing}
    <span class="pill warn">{t('space.missing')}</span>
  {:else}
    <span class="bar" class:low={state?.low} aria-hidden="true">
      <span style:width="{(1 - storage.available / Math.max(storage.total, 1)) * 100}%"></span>
    </span>
    <small>
      {t('space.free', {
        free: fileSize(storage.available),
        total: fileSize(storage.total),
      })}
    </small>
    {#if state?.low}<span class="pill bad">{t('space.low')}</span>{/if}
  {/if}
  {#if state && state.alone > 0}
    <small class="alone">{t('space.alone', { count: state.alone })}</small>
  {/if}
</span>

<style>
  .disk {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.2rem 0.6rem;
  }
  .bar {
    width: 4.5rem;
    height: 6px;
    border-radius: 999px;
    overflow: hidden;
    background: var(--sunken);
  }
  .bar span {
    display: block;
    height: 100%;
    background: var(--text-3);
  }
  .bar.low span {
    background: var(--bad);
  }
  .alone {
    color: var(--bad);
  }
</style>
