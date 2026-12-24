<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { onMount } from 'svelte';

  import { isMoving } from '../lib/agent';
  import type {
    Card,
    Commands,
    Destination,
    Ingest,
    IngestAnswer,
    IngestProgress,
  } from '../lib/agent';
  import { errorMessage, relativeTime } from '../lib/format';
  import { hasMessage, t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';

  /** Only while a card waits for something. */
  const LOOK_EVERY_MS = 10_000;
  const MAX_PROBLEMS = 20;
  /** The person may still be typing the camera. */
  const TYPING_MS = 400;

  let {
    banc,
    project,
    now,
    withDisk,
    onPublished,
  }: {
    banc: Commands;
    project: string;
    now: number;
    /** Runs this once the volume has its disk. */
    withDisk: (then: () => void) => void;
    onPublished: () => void;
  } = $props();

  let cards = $state<Ingest[]>([]);
  let answer = $state<IngestAnswer | null>(null);
  let progress = $state<IngestProgress | null>(null);
  let error = $state('');
  let asking = $state(false);
  let copying = $state(false);
  let source = $state('');
  let day = $state(1);
  let camera = $state('A');
  let looking = false;

  const busy = $derived(copying || cards.some((card) => card.state === 'copying'));

  /** Where the card would go. `null`: not known, the copy will say. */
  let destination = $state<Destination | null>(null);
  let choosing = $state(false);

  $effect(() => {
    const card = { source, day, camera: camera.trim() };
    destination = null;
    choosing = false;
    if (!asking || busy || card.source === '' || card.camera === '' || !card.day) {
      return;
    }
    let stale = false;
    choosing = true;
    const timer = setTimeout(() => {
      void banc
        .planCard(project, card)
        .catch(() => null)
        .then((found) => {
          if (!stale) {
            destination = found;
            choosing = false;
          }
        });
    }, TYPING_MS);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  });

  async function look() {
    if (looking) {
      return;
    }
    looking = true;
    try {
      const watched = document.visibilityState === 'visible' && document.hasFocus();
      cards = await banc.checkCards(project, watched);
    } catch {
      // Not shown as it was: it may tell to format a card.
      cards = [];
    }
    looking = false;
  }

  async function choose() {
    error = '';
    try {
      source = (await banc.chooseSource()) ?? source;
    } catch (e) {
      error = errorMessage(e);
    }
  }

  async function copy(card: Card) {
    copying = true;
    asking = false;
    progress = null;
    answer = null;
    error = '';
    try {
      answer = await banc.copyCard(project, card);
      if (answer.refused.length > 0) {
        asking = true;
        ({ source, day, camera } = card);
      } else {
        source = '';
      }
    } catch (e) {
      error = errorMessage(e);
      asking = true;
    }
    copying = false;
    await look();
    onPublished();
  }

  function reason(code: string): string {
    const key = `error.${code}`;
    return hasMessage(key) ? t(key) : t('error.unknown');
  }

  onMount(() => {
    let stop: (() => void) | undefined;
    void listen<IngestProgress>('banc-ingest', (event) => {
      if (event.payload.project === project) {
        progress = event.payload;
      }
    }).then((unlisten) => (stop = unlisten));
    void look();
    const timer = setInterval(() => {
      if (!copying && cards.some(isMoving)) {
        void look();
      }
    }, LOOK_EVERY_MS);
    return () => {
      clearInterval(timer);
      stop?.();
    };
  });
</script>

{#if copying}
  <p aria-live="polite">
    {#if progress?.step === 'copy'}
      {t('ingest.step.copy', { ...progress.progress })}
    {:else if progress}
      {t('ingest.step.publish', { ...progress.progress })}
    {:else}
      {t('ingest.step.starting')}
    {/if}
    <br /><small>{t('ingest.background')}</small>
  </p>
{:else}
  <button onclick={() => (asking = !asking)} disabled={busy}>{t('ingest.open')}</button>
{/if}
{#if error}<p role="alert">{error}</p>{/if}
{#if answer && answer.refused.length > 0}
  <div role="alert">
    <p>{t('ingest.refused', { n: answer.refused.length })}</p>
    <ul>
      {#each answer.refused.slice(0, MAX_PROBLEMS) as problem, index (index)}
        <li>{t(`ingest.problem.${problem.kind}`, { path: problem.path })}</li>
      {/each}
    </ul>
    {#if answer.refused.length > MAX_PROBLEMS}
      <p>{t('ingest.more', { n: answer.refused.length - MAX_PROBLEMS })}</p>
    {/if}
  </div>
{/if}
{#if answer?.publish_error}
  <p role="alert">{t('ingest.publish_failed', { reason: reason(answer.publish_error) })}</p>
{/if}

{#if asking && !busy}
  <form
    onsubmit={(event) => {
      event.preventDefault();
      const card = { source, day, camera: camera.trim() };
      withDisk(() => void copy(card));
    }}
  >
    <p>
      {t('ingest.source')}
      <button type="button" onclick={choose}>{t('ingest.choose')}</button>
      {#if source}<br /><code>{source}</code>{/if}
    </p>
    <label>
      {t('ingest.day')}
      <input type="number" bind:value={day} min="1" max="999" required />
    </label>
    <label>
      {t('ingest.camera')}
      <input bind:value={camera} maxlength="8" pattern="[A-Za-z0-9]+" required autocomplete="off" />
    </label>
    {#if source}
      <p aria-live="polite">
        {#if choosing}
          {t('ingest.place.looking')}
        {:else if destination?.again}
          {t('ingest.place.again', { folder: destination.folder })}
        {:else if destination}
          {t('ingest.place.new', { folder: destination.folder })}
        {:else}
          {t('ingest.place.unknown')}
        {/if}
      </p>
    {/if}
    <button type="submit" disabled={source === '' || choosing}>{t('ingest.start')}</button>
  </form>
{/if}

{#each cards as card (card.started_at + card.folder + card.source)}
  {#if !(copying && card.state === 'copying')}
    <div class="card">
      <strong>
        {t('ingest.title', {
          folder: card.folder,
          files: card.files,
          size: fileSize(card.bytes),
        })}
      </strong>
      <br />
      <small>
        {t('ingest.from', { source: card.source, when: relativeTime(card.started_at, now) })}
      </small>
      {#if card.state === 'safe'}
        <p class="safe">{t('ingest.state.safe')}</p>
        <small>{t('ingest.confirmed', { when: relativeTime(card.confirmed_at, now) })}</small>
      {:else}
        <p>
          {t(`ingest.state.${card.state}`, {
            copied: card.copied,
            files: card.files,
            at_depot: card.at_depot,
            n: card.changed_total,
            reason: card.stopped ? reason(card.stopped.code) : '',
          })}
          <strong>{t('ingest.keep')}</strong>
        </p>
        {#if card.state === 'waiting' && card.published < card.files && !busy}
          <p>{t('ingest.unpublished', { n: card.files - card.published })}</p>
        {/if}
        {#if card.stopped?.path}<p><code>{card.stopped.path}</code></p>{/if}
        {#if card.changed.length > 0}
          <ul>
            {#each card.changed as path (path)}<li><code>{path}</code></li>{/each}
          </ul>
        {/if}
        {#if card.state === 'interrupted' || card.state === 'stopped'}
          <button
            onclick={() => copy({ source: card.source, day: card.day, camera: card.camera })}
            disabled={busy}
          >
            {t('ingest.resume')}
          </button>
        {/if}
      {/if}
      {#if card.left_out_total > 0}
        <p>{t('ingest.left_out', { n: card.left_out_total })}</p>
        <ul>
          {#each card.left_out as path (path)}<li><code>{path}</code></li>{/each}
        </ul>
      {/if}
    </div>
  {/if}
{/each}

<style>
  p {
    margin: 0.4rem 0;
    overflow-wrap: anywhere;
  }
  form,
  .card {
    margin: 0.5rem 0;
    padding-left: 0.75rem;
    border-left: 3px solid #ddd;
  }
  .safe {
    color: #1b7a3a;
    font-weight: 600;
  }
</style>
