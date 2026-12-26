<!-- What Banc puts on every workstation: one line each, and what waits. -->
<script lang="ts">
  import { onMount } from 'svelte';

  import { api, type Os, type SwitchoverStatus } from '../lib/api';
  import { t } from '../lib/i18n';
  import { hrefOf } from '../lib/routes';
  import { changes, resolveTally, stationsOf, systemsOf, tally, type Tally } from '../lib/software';
  import { isLive } from '../lib/switchover';
  import { whenText } from '../lib/when';
  import CandidateForm from './CandidateForm.svelte';
  import FileButton from './FileButton.svelte';
  import Head from './Head.svelte';
  import PublishBar from './PublishBar.svelte';
  import Sending from './Sending.svelte';
  import type { Team } from './team.svelte';
  import type { Uploads } from './uploads.svelte';

  let { team, uploads }: { team: Team; uploads: Uploads } = $props();

  let dragging = $state(false);
  let change = $state<SwitchoverStatus['change']>(null);

  const view = $derived(team.manifest!);
  const draft = $derived(view.draft);
  const waiting = $derived(changes(view));
  const isWaiting = (id: string) =>
    waiting.some((one) => one.of === 'package' && one.id === id && one.how !== 'removed');
  const resolveWaits = $derived(waiting.some((one) => one.of === 'resolve'));

  const systems = (list: Os[] | null) =>
    list === null ? t('software.all') : list.map((os) => t(`os.${os}`)).join(', ');

  const isFiles = (event: DragEvent) => event.dataTransfer?.types.includes('Files') ?? false;

  function drop(event: DragEvent) {
    if (isFiles(event)) {
      event.preventDefault();
      dragging = false;
      void uploads.send(Array.from(event.dataTransfer?.files ?? []));
    }
  }

  onMount(() => {
    // Only one more line: its own page says what went wrong.
    api.switchover().then(
      (status) => (change = status.change),
      () => undefined,
    );
  });
</script>

<svelte:window
  ondragover={(event) => {
    if (isFiles(event)) {
      event.preventDefault();
      dragging = true;
    }
  }}
  ondragleave={(event) => {
    if (event.relatedTarget === null) {
      dragging = false;
    }
  }}
  ondrop={drop}
/>

{#snippet stations(count: Tally, waits: boolean)}
  {#if waits}
    <span class="warn">{t('software.waiting')}</span>
  {:else if count.failed > 0}
    <span class="bad">{t('software.failed', { n: count.failed })}</span>
  {:else if count.total > 0}
    <span class={count.ready < count.total ? 'warn' : ''}>
      {t('software.ready', { n: count.ready, total: count.total })}
    </span>
  {/if}
{/snippet}

<Head title={t('nav.software')} intro={t('software.intro')}>
  <FileButton
    text={t('packages.upload')}
    multiple
    disabled={uploads.sending !== null}
    onFiles={(files) => uploads.send(files)}
  />
</Head>

<Sending {uploads} />
<PublishBar {team} waits={uploads.waits} />

{#if uploads.news.length > 0}
  <ul class="plain news" aria-live="polite">
    {#each uploads.news as { key, values }, index (index)}<li>{t(key, values)}</li>{/each}
  </ul>
{/if}
{#if uploads.resolve}
  <div class="note asked">
    <div>
      <strong>{t('candidate.resolve', { version: uploads.resolve.version })}</strong>
      <p>{t('candidate.resolve_help')}</p>
    </div>
    <div class="actions">
      <button onclick={() => uploads.answerResolve(true)}>{t('candidate.resolve_yes')}</button>
      <button class="link" onclick={() => uploads.answerResolve(false)}>
        {t('candidate.resolve_no')}
      </button>
    </div>
  </div>
{/if}
{#each uploads.candidates as candidate (candidate.stored.blake3)}
  <CandidateForm {team} {uploads} {candidate} />
{/each}

{#if change && isLive(change)}
  <p class="change">
    {t(`software.change.${change.step === 'planned' ? 'planned' : 'now'}`, {
      version: change.version,
      when: whenText(change.starts_at, team.now),
    })}
    <a href={hrefOf({ page: 'switchover' })}>{t('common.follow')}</a>
  </p>
{/if}

<table class="lines">
  <thead>
    <tr>
      <th>{t('software.name')}</th>
      <th>{t('packages.version')}</th>
      <th>{t('software.systems')}</th>
      <th class="n">{t('software.stations')}</th>
    </tr>
  </thead>
  <tbody>
    <tr>
      <td><a href={hrefOf({ page: 'resolve' })}>{t('software.resolve')}</a></td>
      <td>
        {#if draft.resolve}
          {draft.resolve.version}
        {:else}
          <span class="muted">{t('software.resolve_free')}</span>
        {/if}
      </td>
      <td class="muted">
        {#if draft.resolve}
          {draft.resolve.builds?.length
            ? systems(systemsOf(draft.resolve.builds))
            : t('software.by_hand')}
        {/if}
      </td>
      <td class="n">
        {#if draft.resolve}
          {@render stations(
            resolveTally(draft.resolve.version, team.machines, team.grid),
            resolveWaits,
          )}
        {:else if resolveWaits}
          <span class="warn">{t('software.waiting')}</span>
        {/if}
      </td>
    </tr>
    {#each draft.packages as item (item.id)}
      <tr>
        <td>
          <a href={hrefOf({ page: 'package', id: item.id })} translate="no">{item.id}</a>
          {#if !item.required}<small>{t('packages.optional')}</small>{/if}
        </td>
        <td>{item.version}</td>
        <td class="muted">
          {item.builds.length > 0 ? systems(systemsOf(item.builds)) : t('packages.no_builds')}
        </td>
        <td class="n">
          {@render stations(
            tally(stationsOf(item.id, team.machines, team.grid)),
            isWaiting(item.id),
          )}
        </td>
      </tr>
    {/each}
  </tbody>
</table>
{#if draft.packages.length === 0 && !uploads.waits}
  <p class="muted wide none">{t('packages.empty')}</p>
{/if}

<div class="quiet">
  <a href={hrefOf({ page: 'switchover' })}>{t('switchover.plan')}</a>
  <a href={hrefOf({ page: 'package_new' })}>{t('packages.add')}</a>
  <details>
    <summary>{t('software.more')}</summary>
    <a href={hrefOf({ page: 'copies' })}>{t('packages.ask_above')}</a>
    <br /><a href={hrefOf({ page: 'offload' })}>{t('packages.free_archived')}</a>
    {#if team.files.length > 0}
      <br /><a href={hrefOf({ page: 'stored' })}>{t('packages.files')}</a>
    {/if}
  </details>
  <small>
    {view.published
      ? t('software.published', {
          version: view.published.version,
          when: whenText(view.published.published_at, team.now),
        })
      : t('packages.none_published')}
  </small>
</div>

{#if dragging}<div class="drop" aria-hidden="true"><strong>{t('packages.drop')}</strong></div>{/if}

<style>
  .news {
    margin: 14px 0;
  }
  .news li {
    padding: 2px 0;
  }
  .asked {
    margin-top: 14px;
  }
  .change {
    margin: 14px 0;
  }
  table {
    margin-top: 12px;
  }
  summary {
    font-weight: 400;
    color: var(--muted);
  }
  details a {
    margin: 6px 0 0 16px;
  }
  .none {
    margin-top: 14px;
  }
  .drop {
    position: fixed;
    inset: 0;
    display: grid;
    place-items: center;
    font-size: 20px;
    background: color-mix(in oklch, var(--bg) 88%, transparent);
    outline: 2px dashed var(--accent);
    outline-offset: -14px;
    pointer-events: none;
  }
  @media (max-width: 640px) {
    /* The name and the workstations, then the version and the systems. */
    tr > :nth-child(1) {
      order: 1;
    }
    tr > :nth-child(4) {
      order: 2;
    }
    tr > :nth-child(2) {
      order: 3;
    }
    tr > :nth-child(3) {
      order: 4;
      text-align: right;
    }
  }
</style>
