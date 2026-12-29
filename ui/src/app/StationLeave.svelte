<!-- Before this computer is turned off: sends the work others may need. -->
<script lang="ts">
  import { handOverNotes, progressValues, type Commands, type HandOverReport } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import type { Projects } from './projects.svelte';
  import Row from './Row.svelte';

  let { banc, projects }: { banc: Commands; projects: Projects } = $props();

  let report = $state<HandOverReport | null>(null);
  let error = $state('');
  const working = $derived(projects.working?.what === 'leave');
  const progress = $derived(projects.progress);

  async function leave() {
    report = null;
    error = '';
    projects.setBusy('leave', null, true);
    try {
      report = await banc.handOver();
    } catch (e) {
      error = errorMessage(e);
    }
    projects.setBusy('leave', null, false);
    await projects.load();
  }
</script>

<Row title={t('leave.title')}>
  {#if working}
    <p>
      {#if progress?.path}
        {t('projects.progress', progressValues(progress))}
      {:else if progress}
        {t('leave.sending', { done: progress.done, total: progress.total })}
      {:else}
        {t('leave.working')}
      {/if}
    </p>
  {:else if error}
    <p role="alert">{t('leave.failed', { reason: error })}</p>
  {:else if report}
    {const [first, ...others] = $derived(handOverNotes(report))}
    {#if first}
      <p class={report.state === 'ready' ? 'ok' : 'bad'}>
        <strong>{t(first.key, first.values)}</strong>
      </p>
    {/if}
    {#each others as note (note.key)}<p>{t(note.key, note.values)}</p>{/each}
  {:else}
    <p class="muted">{t('leave.intro')}</p>
  {/if}
  {#snippet action()}
    <button
      class="link"
      onclick={leave}
      disabled={projects.busy || projects.volume !== 'ready'}
      aria-busy={working}
    >
      {report || error ? t('leave.again') : t('leave.action')}
    </button>
  {/snippet}
</Row>
