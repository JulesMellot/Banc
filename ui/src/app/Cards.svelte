<!-- The camera cards copied into a project. Each has one plain answer: may it
     be formatted or not. -->
<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { onMount, untrack } from 'svelte';

  import { isMoving } from '../lib/agent';
  import type {
    Card,
    Commands,
    Destination,
    Ingest,
    IngestAnswer,
    IngestProgress,
  } from '../lib/agent';
  import { cardAnswer, cardDays, cardDetail, cardName } from '../lib/cards';
  import { errorMessage, reasonText } from '../lib/format';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import { whenText } from '../lib/when';

  /** Only while a card waits for something. */
  const LOOK_EVERY_MS = 10_000;
  /** The copy has written its first lines by then. */
  const STARTED_MS = 1500;
  const MAX_PROBLEMS = 20;
  /** The person may still be typing the camera. */
  const TYPING_MS = 400;

  let {
    banc,
    project,
    now,
    shown,
    copies,
    withDisk,
    onPublished,
    onSend,
  }: {
    banc: Commands;
    project: string;
    now: number;
    /** Someone may be looking: no notification is needed then. */
    shown: boolean;
    /** Changes when files were copied another way. */
    copies: number;
    /** Runs this once the volume has its disk. */
    withDisk: (then: () => void) => void;
    onPublished: () => void;
    /** What was copied here and did not leave. */
    onSend: () => void;
  } = $props();

  let cards = $state<Ingest[]>([]);
  let looked = $state(false);
  let answer = $state<IngestAnswer | null>(null);
  let progress = $state<IngestProgress | null>(null);
  let error = $state('');
  let asking = $state(false);
  let copying = $state(false);
  let source = $state('');
  let day = $state(1);
  let camera = $state('A');
  /** The cards whose story is unfolded. */
  let open = $state<string[]>([]);
  let looking = false;

  const busy = $derived(copying || cards.some((card) => card.state === 'copying'));
  const days = $derived(cardDays(cards));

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
      const watched = shown && document.visibilityState === 'visible' && document.hasFocus();
      cards = await banc.checkCards(project, watched);
    } catch {
      // Not shown as it was: it may tell to format a card.
      cards = [];
    }
    looked = true;
    looking = false;
  }

  function ask() {
    asking = !asking;
    error = '';
    const last = days[0]?.day;
    if (asking && source === '' && last !== undefined) {
      day = last;
    }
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
    const started = setTimeout(() => void look(), STARTED_MS);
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
    clearTimeout(started);
    copying = false;
    progress = null;
    await look();
    onPublished();
  }

  const id = (card: Ingest) => `${card.started_at} ${card.folder} ${card.source}`;
  const toggle = (card: Ingest) =>
    (open = open.includes(id(card)) ? open.filter((one) => one !== id(card)) : [...open, id(card)]);

  $effect(() => {
    void copies;
    if (shown) {
      untrack(() => void look());
    }
  });

  onMount(() => {
    let stop: (() => void) | undefined;
    void listen<IngestProgress>('banc-ingest', (event) => {
      if (event.payload.project === project) {
        progress = event.payload;
      }
    }).then((unlisten) => (stop = unlisten));
    const timer = setInterval(() => {
      if (shown && (copying || cards.some(isMoving))) {
        void look();
      }
    }, LOOK_EVERY_MS);
    return () => {
      clearInterval(timer);
      stop?.();
    };
  });
</script>

{#snippet button()}
  {#if !asking}
    <button onclick={ask} disabled={busy}>{t('ingest.open')}</button>
  {/if}
{/snippet}

{#snippet leftOut(card: Ingest)}
  {#if card.left_out_total > 0}
    <p class="warn">{t('ingest.left_out', { n: card.left_out_total })}</p>
    <ul class="names">
      {#each card.left_out as path (path)}<li>{path}</li>{/each}
    </ul>
  {/if}
{/snippet}

{#snippet story(card: Ingest)}
  {@const detail = cardDetail(card)}
  <div class="stack">
    {#if detail}<p>{t(detail.key, detail.values)}</p>{/if}
    {#if card.stopped?.path}<p><code>{card.stopped.path}</code></p>{/if}
    {#if card.changed.length > 0}
      <ul class="names">
        {#each card.changed as path (path)}<li>{path}</li>{/each}
      </ul>
    {/if}
    {#if card.state === 'waiting' && card.published < card.files && !busy}
      <div class="actions">
        <p>{t('ingest.unpublished', { n: card.files - card.published })}</p>
        <button class="link" onclick={onSend}>{t('ingest.send')}</button>
      </div>
    {/if}
    {#if !card.loose && (card.state === 'interrupted' || card.state === 'stopped')}
      <button
        onclick={() => copy({ source: card.source, day: card.day, camera: card.camera })}
        disabled={busy}
      >
        {t('ingest.resume')}
      </button>
    {/if}
    {@render leftOut(card)}
    <p class="muted">
      {t('ingest.from', {
        source: card.source,
        folder: card.folder,
        files: card.files,
        when: whenText(card.started_at, now),
      })}
      {#if card.state === 'safe'}
        {t('ingest.confirmed', { when: whenText(card.confirmed_at, now) })}
      {/if}
    </p>
  </div>
{/snippet}

{#if asking && !busy}
  <div class="part">
    <h2>{t('ingest.open')}</h2>
  </div>
  <form
    class="note"
    onsubmit={(event) => {
      event.preventDefault();
      const card = { source, day, camera: camera.trim() };
      withDisk(() => void copy(card));
    }}
  >
    <div class="source">
      <strong>{t('ingest.source')}</strong>
      <div class="actions">
        <button type="button" onclick={choose}>{t('ingest.choose')}</button>
        {#if source}<code>{source}</code>{/if}
      </div>
    </div>
    <div class="fields">
      <label>
        {t('ingest.day')}
        <input type="number" bind:value={day} min="1" max="999" required />
      </label>
      <label>
        {t('ingest.camera')}
        <input
          bind:value={camera}
          maxlength="8"
          pattern="[A-Za-z0-9]+"
          required
          autocomplete="off"
          placeholder={t('ingest.camera_hint')}
        />
      </label>
    </div>
    {#if source}
      <p class="muted" aria-live="polite">
        {#if choosing}
          {t('ingest.place.looking')}
        {:else if destination}
          {@const name = cardName({ camera, folder: destination.folder })}
          {t(destination.again ? 'ingest.place.again' : 'ingest.place.new', {
            card: t(name.key, name.values),
          })}
          <br /><small>{destination.folder}</small>
        {:else}
          {t('ingest.place.unknown')}
        {/if}
      </p>
    {/if}
    <div class="actions">
      <button type="submit" disabled={source === '' || choosing}>{t('ingest.start')}</button>
      <button type="button" class="link" onclick={ask}>{t('ingest.cancel')}</button>
    </div>
  </form>
{/if}

<div class="stack messages" aria-live="polite">
  {#if error}<p role="alert">{error}</p>{/if}
  {#if answer && answer.refused.length > 0}
    <p role="alert">{t('ingest.refused', { n: answer.refused.length })}</p>
    <ul class="names">
      {#each answer.refused.slice(0, MAX_PROBLEMS) as problem, index (index)}
        <li>{t(`ingest.problem.${problem.kind}`, { path: problem.path })}</li>
      {/each}
    </ul>
    {#if answer.refused.length > MAX_PROBLEMS}
      <p>{t('ingest.more', { n: answer.refused.length - MAX_PROBLEMS })}</p>
    {/if}
  {/if}
  {#if answer?.publish_error}
    <p role="alert">
      {t('ingest.publish_failed', { reason: reasonText(answer.publish_error) })}
      <button class="link" onclick={onSend} disabled={busy}>{t('ingest.send')}</button>
    </p>
  {/if}
</div>

{#if days.length === 0}
  <div class="part">
    <h2>{t('ingest.cards')}</h2>
    {@render button()}
  </div>
  {#if copying}
    <p class="warn">{t('ingest.step.starting')}</p>
  {:else if looked && !asking}
    <p class="muted">{t('ingest.none')}</p>
  {/if}
{/if}
{#each days as group, index (group.day)}
  <div class="part">
    <h2>{t('ingest.cards_of_day', { day: group.day })}</h2>
    {#if index === 0}{@render button()}{/if}
  </div>
  <table>
    <tbody>
      {#each group.cards as card (id(card))}
        {@const name = cardName(card)}
        {@const said = cardAnswer(card, copying ? progress : null)}
        {@const told = open.includes(id(card)) || said.level === 'bad'}
        {@const warned = card.left_out_total > 0}
        <tr class:told={told || warned || card.state === 'copying'}>
          <td>
            <button class="link name" onclick={() => toggle(card)} aria-expanded={told}>
              {t(name.key, name.values)}
            </button>
          </td>
          <td class="n muted">{fileSize(card.bytes)}</td>
          <td class="answer">
            <span class={said.level}>{t(said.text.key, said.text.values)}</span>
            {#if said.percent !== null}
              <progress max="100" value={said.percent} aria-label={t(name.key, name.values)}
              ></progress>
            {/if}
          </td>
        </tr>
        {#if card.state === 'copying'}
          <tr class="more">
            <td colspan="3">
              <p class="muted">
                {#if copying && progress}
                  {t(`ingest.step.${progress.step}`, { ...progress.progress })}<br />
                {/if}
                {t('ingest.background')}
              </p>
            </td>
          </tr>
        {:else if told}
          <tr class="more"><td colspan="3">{@render story(card)}</td></tr>
        {:else if warned}
          <tr class="more">
            <td colspan="3"><div class="stack">{@render leftOut(card)}</div></td>
          </tr>
        {/if}
      {/each}
    </tbody>
  </table>
{/each}

<style>
  .part h2 {
    font-size: 14px;
    font-stretch: 100%;
  }
  form.note {
    max-width: 560px;
    gap: 16px;
  }
  .source {
    display: grid;
    gap: 6px;
  }
  .fields {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 14px;
  }
  .messages > :first-child {
    margin-top: 12px;
  }
  .name {
    text-decoration-color: transparent;
  }
  .name:hover:not(:disabled) {
    text-decoration-color: currentColor;
  }
  .answer {
    width: 42%;
    min-width: 200px;
  }
  .answer progress {
    max-width: 150px;
    margin-top: 6px;
  }
  .told td {
    border-bottom: 0;
  }
  .more td {
    padding-top: 0;
    padding-bottom: 14px;
  }
</style>
