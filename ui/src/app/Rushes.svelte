<!-- The rushes in Resolve: import them, then make their proxies. On a click. -->
<script lang="ts">
  import { onMount, untrack } from 'svelte';

  import { proxyEnd, proxyFailures, proxySkips, rushesBlock } from '../lib/agent';
  import type {
    Commands,
    ConsolidationGroup,
    ProxyPlan,
    RushesAnswer,
    RushesState,
    RushesStep,
  } from '../lib/agent';
  import { duration, errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import { whenText } from '../lib/when';
  import Listing from './Listing.svelte';

  /** Only while proxies are made. */
  const LOOK_EVERY_MS = 5000;

  let {
    banc,
    project,
    resolveOpen,
    now,
    shown,
    copies,
  }: {
    banc: Commands;
    project: string;
    resolveOpen: boolean;
    now: number;
    shown: boolean;
    /** Changes when files were copied. */
    copies: number;
  } = $props();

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

  $effect(() => {
    void copies;
    untrack(() => {
      if (!working) {
        void does();
      }
    });
  });

  onMount(() => {
    const timer = setInterval(() => {
      if (running && !working && shown) {
        void does();
      }
    }, LOOK_EVERY_MS);
    return () => clearInterval(timer);
  });
</script>

{#snippet groups(all: ConsolidationGroup[])}
  {#each all as group (group.key)}
    <Listing text={group.key} names={group.names} n={group.n} />
  {/each}
{/snippet}

<div class="part">
  <h3>{t('rushes.title')}</h3>
  {#if running}
    <button onclick={() => does('stop')} disabled={known?.stopping}>
      {t(known?.stopping ? 'rushes.stopping' : 'rushes.stop')}
    </button>
  {:else}
    <div class="actions">
      <button onclick={() => does('import')} disabled={working || !resolveOpen}>
        {t('rushes.import')}
      </button>
      <button onclick={() => does('plan')} disabled={working || !resolveOpen}>
        {t('rushes.proxies')}
      </button>
    </div>
  {/if}
</div>

<div class="stack" aria-live="polite">
  {#if running && run}
    <p>
      {t('rushes.running', {
        done: run.done,
        total: run.total,
        name: run.current ?? '',
        percent: run.percent,
      })}
    </p>
    <progress max="100" value={run.percent} aria-label={t('rushes.proxies')}></progress>
    <p class="muted">{t('rushes.background')}</p>
  {:else}
    <p class="muted">{t(resolveOpen ? 'rushes.intro' : 'rushes.need_resolve')}</p>
  {/if}

  {#if known?.to_import && !running}<p class="warn">{t('rushes.to_import')}</p>{/if}
  {#if working && !running}<p>{t('rushes.working')}</p>{/if}
  {#if error}<p role="alert">{error}</p>{/if}
  {#if blocked}<p role="alert">{t(blocked.key, blocked.values)}</p>{/if}

  {#if known?.lost}
    <div class="note">
      <p role="alert">{t('rushes.lost')}</p>
      <div class="actions">
        <button onclick={() => does('resume')} disabled={working}>{t('rushes.resume')}</button>
      </div>
    </div>
  {/if}
  {#if known?.leftover && !running}
    <div class="actions">
      <p>{t('rushes.leftover')}</p>
      <button class="link" onclick={() => does('stop')} disabled={working || !resolveOpen}>
        {t('rushes.tidy')}
      </button>
    </div>
  {/if}

  {#if plan}
    <div class="note">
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
      {#if !plan.fits}<p role="alert">{t('rushes.plan.no_space')}</p>{/if}
      {@render groups(proxySkips(plan))}
      <div class="actions">
        {#if plan.fits && (plan.render > 0 || plan.link > 0)}
          <button onclick={() => does('render')} disabled={working || !resolveOpen}>
            {t(plan.render > 0 ? 'rushes.start' : 'rushes.link')}
          </button>
          <button class="link" onclick={() => (plan = null)}>{t('rushes.cancel')}</button>
        {:else}
          <button class="link" onclick={() => (plan = null)}>{t('common.close')}</button>
        {/if}
      </div>
    </div>
  {:else}
    {#if imported}
      <p class="muted">
        {t('rushes.imported', {
          when: whenText(imported.at, now),
          imported: imported.imported,
          already: imported.already,
        })}
      </p>
      {#if imported.later.length > 0}
        <p class="warn">{t('rushes.later', { bins: imported.later.join(', ') })}</p>
      {/if}
      {#if imported.refused.count > 0}
        <Listing text="rushes.refused" names={imported.refused.names} n={imported.refused.count} />
      {/if}
      {#if imported.unread.count > 0}
        <Listing text="rushes.unread" names={imported.unread.names} n={imported.unread.count} />
      {/if}
    {/if}
    {#if run && ended}
      <p>{t(ended.key, ended.values)}</p>
      {@render groups(proxyFailures(run))}
    {/if}
  {/if}
</div>
