<script lang="ts">
  import { onMount } from 'svelte';

  import { proxyEnd, proxyFailures, proxySkips, rushesBlock } from '../lib/agent';
  import type {
    Commands,
    ConsolidationGroup,
    ProxyPlan,
    RushesAnswer,
    RushesState,
    RushesStep,
  } from '../lib/agent';
  import { duration, errorMessage, relativeTime } from '../lib/format';
  import { t } from '../lib/i18n';
  import type { MessageKey } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';

  /** Only while proxies are made. */
  const LOOK_EVERY_MS = 5000;
  /** Names shown for each group. */
  const MAX_NAMES = 10;

  let {
    banc,
    project,
    resolveOpen,
    now,
  }: { banc: Commands; project: string; resolveOpen: boolean; now: number } = $props();

  let known = $state<RushesState | null>(null);
  let plan = $state<ProxyPlan | null>(null);
  let block = $state<Extract<RushesAnswer, { state: 'blocked' }> | null>(null);
  let working = $state(false);
  let error = $state('');

  const run = $derived(known?.run ?? null);
  const running = $derived(known?.running ?? false);
  const imported = $derived(known?.import ?? null);
  const blocked = $derived(block === null ? null : rushesBlock(block.reason, block.detail));
  const ended = $derived(run === null || running ? null : proxyEnd(run));

  function take(answer: RushesAnswer) {
    if (answer.state === 'known') {
      known = answer;
    } else if (answer.state === 'plan') {
      plan = answer;
    } else {
      block = answer;
    }
  }

  async function does(step?: RushesStep) {
    working = true;
    error = '';
    block = null;
    plan = null;
    try {
      take(await banc.rushes(project, step));
      if (step !== undefined) {
        // An answer that blocks may come with something to tidy up.
        take(await banc.rushes(project));
      }
    } catch (e) {
      error = errorMessage(e);
    }
    working = false;
  }

  onMount(() => {
    void does();
    const timer = setInterval(() => {
      if (running && !working) {
        void does();
      }
    }, LOOK_EVERY_MS);
    return () => clearInterval(timer);
  });
</script>

{#snippet names(key: MessageKey, n: number, listed: string[])}
  <p>{t(key, { n })}</p>
  <ul>
    {#each listed.slice(0, MAX_NAMES) as name, index (index)}<li>{name}</li>{/each}
  </ul>
  {#if n > MAX_NAMES}
    <p>{t('ingest.more', { n: n - Math.min(listed.length, MAX_NAMES) })}</p>
  {/if}
{/snippet}

{#snippet groups(all: ConsolidationGroup[])}
  {#each all as group (group.key)}{@render names(group.key, group.n, group.names)}{/each}
{/snippet}

<div class="rushes">
  <strong>{t('rushes.title')}</strong>
  <p><small>{t('rushes.intro')}</small></p>

  {#if running && run}
    <p aria-live="polite">
      {t('rushes.running', {
        done: run.done,
        total: run.total,
        name: run.current ?? '',
        percent: run.percent,
      })}
      <br /><small>{t('rushes.background')}</small>
    </p>
    {#if known?.stopping}
      <p>{t('rushes.stopping')}</p>
    {:else}
      <button onclick={() => does('stop')}>{t('rushes.stop')}</button>
    {/if}
  {:else}
    <button onclick={() => does('import')} disabled={working || !resolveOpen}>
      {t('rushes.import')}
    </button>
    <button onclick={() => does('plan')} disabled={working || !resolveOpen}>
      {t('rushes.proxies')}
    </button>
    {#if !resolveOpen}<p><small>{t('rushes.need_resolve')}</small></p>{/if}
  {/if}

  {#if working && !running}<p aria-live="polite">{t('rushes.working')}</p>{/if}
  {#if error}<p role="alert">{error}</p>{/if}
  {#if blocked}<p role="alert">{t(blocked.key, blocked.values)}</p>{/if}

  {#if known?.lost}
    <p role="alert">{t('rushes.lost')}</p>
    <button onclick={() => does('resume')} disabled={working}>{t('rushes.resume')}</button>
  {/if}
  {#if known?.leftover && !running}
    <p>{t('rushes.leftover')}</p>
    <button class="ghost" onclick={() => does('stop')} disabled={working || !resolveOpen}>
      {t('rushes.tidy')}
    </button>
  {/if}

  {#if plan}
    {#if plan.render === 0 && plan.link === 0}<p>{t('rushes.plan.nothing')}</p>{/if}
    {#if plan.link > 0}<p>{t('rushes.plan.link', { n: plan.link })}</p>{/if}
    {#if plan.render > 0}
      <p>
        {t('rushes.plan.render', {
          n: plan.render,
          duration: duration(plan.seconds),
          size: fileSize(plan.bytes),
          available: fileSize(plan.available),
        })}
      </p>
      <p>{t('rushes.plan.warning')}</p>
    {/if}
    {#if !plan.fits}
      <p role="alert">{t('rushes.plan.no_space')}</p>
    {:else if plan.render > 0 || plan.link > 0}
      <button onclick={() => does('render')} disabled={working || !resolveOpen}>
        {t(plan.render > 0 ? 'rushes.start' : 'rushes.link')}
      </button>
      <button class="ghost" onclick={() => (plan = null)}>{t('rushes.cancel')}</button>
    {/if}
    {@render groups(proxySkips(plan))}
  {:else}
    {#if imported}
      <p>
        {t('rushes.imported', {
          when: relativeTime(imported.at, now),
          imported: imported.imported,
          already: imported.already,
        })}
      </p>
      {#if imported.later.length > 0}
        <p role="alert">{t('rushes.later', { bins: imported.later.join(', ') })}</p>
      {/if}
      {#if imported.refused.count > 0}
        {@render names('rushes.refused', imported.refused.count, imported.refused.names)}
      {/if}
      {#if imported.unread.count > 0}
        {@render names('rushes.unread', imported.unread.count, imported.unread.names)}
      {/if}
    {/if}
    {#if run && ended}
      <p>{t(ended.key, ended.values)}</p>
      {@render groups(proxyFailures(run))}
    {/if}
  {/if}
</div>

<style>
  .rushes {
    margin: 0.75rem 0;
  }
  p,
  ul {
    margin: 0.4rem 0;
    overflow-wrap: anywhere;
  }
</style>
