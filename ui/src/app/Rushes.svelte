<!-- The files of the project in Resolve: Banc brings them by itself, and makes
     the proxies on a click. -->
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
  import { bringing } from '../lib/bringing';
  import { duration, errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import { onProxies as linksOf } from '../lib/on-proxies';
  import { fileSize } from '../lib/manifest';
  import { whenText } from '../lib/when';
  import Listing from './Listing.svelte';

  const LOOK_EVERY_MS = 5000;
  /** While nothing goes on: Banc may start by itself. */
  const QUIET_LOOKS = 4;

  let {
    banc,
    project,
    onProxies,
    resolveOpen,
    now,
    shown,
    copies,
  }: {
    banc: Commands;
    project: string;
    /** Clips that wait for their originals, for the whole team. */
    onProxies: number | undefined;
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
  const importing = $derived(known?.importing ?? false);
  const linking = $derived(known?.linking ?? false);
  const small = $derived(linksOf(onProxies, known));
  const imported = $derived(known?.import?.at ? known.import : null);
  const files = $derived(bringing(known, resolveOpen));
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

  /** Leaves what the person reads in place. */
  async function look() {
    try {
      const answer = await banc.rushes(project);
      if (answer.state === 'known') {
        known = answer;
      }
    } catch {
      // The next one may answer.
    }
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
    let count = 0;
    const timer = setInterval(() => {
      count += 1;
      const isBusy = running || importing || linking || working;
      if (shown && (isBusy || (resolveOpen && count % QUIET_LOOKS === 0))) {
        void look();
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
  {#if running || importing || linking}
    <button onclick={() => does('stop')} disabled={known?.stopping}>
      {t(known?.stopping ? 'rushes.stopping' : 'rushes.stop')}
    </button>
  {:else}
    <div class="actions">
      {#if files?.again}
        <button onclick={() => does('import')} disabled={working || !resolveOpen}>
          {t(files.again)}
        </button>
      {/if}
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
  {:else if importing && known?.import}
    <p>
      {t('rushes.importing', { done: known.import.done, total: known.import.total })}
    </p>
    <progress max={known.import.total} value={known.import.done} aria-label={t('rushes.title')}
    ></progress>
    <p class="muted">{t('rushes.importing.background')}</p>
  {:else if linking && known?.import?.links}
    {const { tried, total } = $derived(known.import.links)}
    <p>{t('rushes.linking', { tried, total })}</p>
    <progress max={total} value={tried} aria-label={t('rushes.title')}></progress>
    <p class="muted">{t('rushes.importing.background')}</p>
  {:else}
    <p class="muted">{t(resolveOpen ? 'rushes.intro' : 'rushes.need_resolve')}</p>
  {/if}

  {#if files?.line}<p class={files.level}>{t(files.line.key, files.line.values)}</p>{/if}
  {#if working && !running && !importing && !linking}<p>{t('rushes.working')}</p>{/if}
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

  {#if small.line}<p class="muted">{t(small.line.key, small.line.values)}</p>{/if}
  {#if small.groups.length > 0 || small.stopped}
    <div class={small.ask ? 'note' : 'stack'}>
      {#if small.stopped}<p role="alert">{t('rushes.links_stopped')}</p>{/if}
      {@render groups(small.groups)}
      {#if small.ask}
        <div class="actions">
          <button onclick={() => does('link')} disabled={working || running || !resolveOpen}>
            {t('rushes.link_anyway')}
          </button>
        </div>
      {/if}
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
    {#if imported && !importing}
      <p class="muted">
        {t('rushes.imported', {
          when: whenText(imported.at, now),
          imported: imported.imported,
          already: imported.already,
        })}
      </p>
      {#if imported.refused.count > 0}
        <Listing text="rushes.refused" names={imported.refused.names} n={imported.refused.count} />
      {/if}
      {#if imported.unread.count > 0}
        <Listing text="rushes.unread" names={imported.unread.names} n={imported.unread.count} />
      {/if}
    {/if}
    {#if known?.import && known.import.elsewhere.length > 0}
      <Listing text="rushes.elsewhere" names={known.import.elsewhere} />
    {/if}
    {#if run && ended}
      <p>{t(ended.key, ended.values)}</p>
      {@render groups(proxyFailures(run))}
    {/if}
  {/if}
</div>
