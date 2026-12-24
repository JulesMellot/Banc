<script lang="ts">
  import {
    handOverNotes,
    type Commands,
    type HandOverReport,
    type SyncProgress,
  } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';

  let {
    banc,
    progress,
    disabled,
    onBusy,
    onDone,
  }: {
    banc: Commands;
    progress: SyncProgress | null;
    disabled: boolean;
    onBusy: (busy: boolean) => void;
    onDone: () => Promise<void>;
  } = $props();

  let working = $state(false);
  let report = $state<HandOverReport | null>(null);
  let error = $state('');

  async function leave() {
    working = true;
    report = null;
    error = '';
    onBusy(true);
    try {
      report = await banc.handOver();
    } catch (e) {
      error = errorMessage(e);
    }
    working = false;
    onBusy(false);
    await onDone();
  }
</script>

<section>
  <h3>{t('leave.title')}</h3>
  <p>{t('leave.intro')}</p>
  <button class="ghost" onclick={leave} disabled={disabled || working}>
    {report || error ? t('leave.again') : t('leave.action')}
  </button>
  {#if working}
    <p aria-live="polite">
      {#if progress?.path}
        {t('projects.progress', { ...progress })}
      {:else if progress}
        {t('leave.sending', { done: progress.done, total: progress.total })}
      {:else}
        {t('leave.working')}
      {/if}
    </p>
  {:else if error}
    <p role="alert">{t('leave.failed', { reason: error })}</p>
  {:else if report}
    {@const [first, ...others] = handOverNotes(report)}
    {#if first}
      <p role={report.state === 'ready' ? 'status' : 'alert'}>
        <strong>{t(first.key, first.values)}</strong>
      </p>
    {/if}
    {#each others as note (note.key)}
      <p>{t(note.key, note.values)}</p>
    {/each}
  {/if}
</section>

<style>
  p {
    margin: 0.4rem 0;
    overflow-wrap: anywhere;
  }
</style>
