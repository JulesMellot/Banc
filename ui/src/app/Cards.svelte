<!-- The camera cards copied into a project. Each has one plain answer: may it
     be formatted or not. -->
<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { onMount, untrack } from 'svelte';

  import { isMoving } from '../lib/agent';
  import type {
    Card,
    CardQuestion,
    Commands,
    Ingest,
    IngestAnswer,
    IngestEvent,
    IngestProgress,
  } from '../lib/agent';
  import {
    cardAnswer,
    cardDays,
    cardDetail,
    cardName,
    cardSteps,
    heldBack,
    mayMove,
    questionText,
  } from '../lib/cards';
  import { errorMessage, reasonText } from '../lib/format';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import { recall, remember } from '../lib/remember';
  import { whenText } from '../lib/when';
  import Listing from './Listing.svelte';

  /** Only while a card waits for something. */
  const LOOK_EVERY_MS = 10_000;
  /** The copy has written its first lines by then. */
  const STARTED_MS = 1500;
  const MAX_PROBLEMS = 20;

  let {
    banc,
    project,
    now,
    shown,
    copies,
    main,
    withDisk,
    onSort,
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
    /** Nothing else to do here: there is no Resolve. */
    main: boolean;
    /** Shows the plan of what is no card. */
    onSort: (source: string) => void;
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
  let copying = $state(false);
  let sending = $state(false);
  /** What Banc cannot know of the card that was chosen. */
  let question = $state<CardQuestion | null>(null);
  let notCard = $state(false);
  /** The card that changes place. */
  let moving = $state('');
  let day = $state(1);
  let camera = $state('A');
  let later = $state(recall('rushes_later', false));
  /** The cards whose story is unfolded. */
  let open = $state<string[]>([]);
  let looking = false;

  const busy = $derived(copying || cards.some((card) => card.state === 'copying'));
  const days = $derived(cardDays(cards));
  const held = $derived(heldBack(cards));
  /** The card that was just copied. */
  const placed = $derived(
    answer?.stopped ? undefined : cards.find((card) => card.folder === answer?.folder),
  );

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

  function clear() {
    question = null;
    notCard = false;
    moving = '';
    answer = null;
    error = '';
  }

  async function choose() {
    clear();
    try {
      const source = await banc.chooseSource();
      if (source !== null) {
        withDisk(() => void copy(() => banc.shootCard(project, source, later), source));
      }
    } catch (e) {
      error = errorMessage(e);
    }
  }

  const copyAs = (card: Card, rushesLater: boolean) =>
    withDisk(() => void copy(() => banc.copyCard(project, card, rushesLater), card.source));

  async function copy(run: () => Promise<IngestAnswer>, source: string) {
    clear();
    copying = true;
    progress = null;
    const started = setTimeout(() => void look(), STARTED_MS);
    try {
      const said = await run();
      if (said.question) {
        question = said.question;
        ({ day, camera } = said.question);
      } else if (said.choose) {
        notCard = true;
        onSort(source);
      } else {
        answer = said;
      }
    } catch (e) {
      error = errorMessage(e);
    }
    clearTimeout(started);
    copying = false;
    progress = null;
    await look();
    if (answer !== null) {
      onPublished();
    }
  }

  /** The rushes held back leave, or a card changes place. */
  async function act(run: () => Promise<IngestAnswer>) {
    clear();
    sending = true;
    try {
      const said = await run();
      answer = { publish_error: said.publish_error ?? null };
    } catch (e) {
      error = errorMessage(e);
    }
    sending = false;
    await look();
    onPublished();
  }

  function startMove(card: Ingest) {
    clear();
    moving = id(card);
    ({ day, camera } = card);
  }

  /** All of the question, on a small window too. Enter answers it. */
  function inSight(form: HTMLFormElement) {
    form.querySelector('input')?.focus({ preventScroll: true });
    form.scrollIntoView({ block: 'nearest' });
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
    void listen<IngestEvent>('banc-ingest', (event) => {
      if (event.payload.project === project && event.payload.step !== 'destination') {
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
  <button class={{ primary: main }} onclick={choose} disabled={busy || sending} aria-busy={copying}>
    {t('ingest.open')}
  </button>
{/snippet}

{#snippet laterChoice()}
  <label class="check later">
    <input
      type="checkbox"
      bind:checked={later}
      onchange={() => remember('rushes_later', later)}
      disabled={busy}
    />
    {t('ingest.later')}
  </label>
  {#if later}<p class="muted">{t('ingest.later.hint')}</p>{/if}
{/snippet}

{#snippet fields(dayToo: boolean, cameraToo: boolean)}
  <div class="fields">
    {#if dayToo}
      <label>
        {t('ingest.day')}
        <input type="number" bind:value={day} min="1" max="999" required />
      </label>
    {/if}
    {#if cameraToo}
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
    {/if}
  </div>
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
  {const detail = $derived(cardDetail(card))}
  <div class="stack">
    {#if detail}<p>{t(detail.key, detail.values)}</p>{/if}
    {#if card.stopped?.path}<p><code>{card.stopped.path}</code></p>{/if}
    {#if card.changed.length > 0}
      <ul class="names">
        {#each card.changed as path (path)}<li>{path}</li>{/each}
      </ul>
    {/if}
    {#if card.state === 'waiting' && card.published + (card.held ?? 0) < card.files && !busy}
      <div class="actions">
        <p>{t('ingest.unpublished', { n: card.files - card.published - (card.held ?? 0) })}</p>
        <button class="link" onclick={onSend}>{t('ingest.send')}</button>
      </div>
    {/if}
    {#if !card.loose && (card.state === 'interrupted' || card.state === 'stopped')}
      <button
        onclick={() =>
          copyAs(
            { source: card.source, day: card.day, camera: card.camera },
            card.rushes_later ?? false,
          )}
        disabled={busy}
      >
        {t('ingest.resume')}
      </button>
    {/if}
    {@render leftOut(card)}
    {#if (card.unlinked_total ?? 0) > 0}
      <Listing text="ingest.unlinked" names={card.unlinked ?? []} n={card.unlinked_total} />
    {/if}
    {#if mayMove(card) && !busy && !sending}
      {#if moving === id(card)}
        <form
          class="note"
          onsubmit={(event) => {
            event.preventDefault();
            void act(() => banc.moveCard(project, card.folder, day, camera.trim()));
          }}
        >
          {@render fields(true, true)}
          <div class="actions">
            <button type="submit">{t('ingest.move.start')}</button>
            <button type="button" class="link" onclick={() => (moving = '')}>
              {t('ingest.cancel')}
            </button>
          </div>
        </form>
      {:else}
        <button class="link" onclick={() => startMove(card)}>{t('ingest.move')}</button>
      {/if}
    {/if}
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

<div class="stack messages" aria-live="polite">
  {#if error}<p role="alert">{error}</p>{/if}
  {#if notCard}<p class="warn">{t('ingest.not_a_card')}</p>{/if}
  {#if placed}
    {const name = $derived(cardName(placed))}
    <p class="ok">{t('ingest.placed', { card: t(name.key, name.values), day: placed.day })}</p>
  {/if}
  {#if answer?.refused && answer.refused.length > 0}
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

{#if question && !busy}
  {const asked = $derived(question)}
  {const text = $derived(questionText(asked))}
  <form
    class="note apart"
    {@attach inSight}
    onsubmit={(event) => {
      event.preventDefault();
      copyAs({ source: asked.source, day, camera: camera.trim() }, later);
    }}
  >
    <p>{t(text.key, text.values)}</p>
    <code>{asked.source}</code>
    {#if !asked.day_known || !asked.camera_known}
      {@render fields(!asked.day_known, !asked.camera_known)}
    {/if}
    <div class="actions">
      <button type="submit">{t('ingest.start')}</button>
      {#if !asked.is_card}
        <button
          type="button"
          class="link"
          onclick={() => {
            // Read first: `asked` goes with the question.
            const { source } = asked;
            clear();
            onSort(source);
          }}
        >
          {t('ingest.sort')}
        </button>
      {/if}
      <button type="button" class="link" onclick={clear}>{t('ingest.cancel')}</button>
    </div>
  </form>
{/if}

{#if held}
  <div class="note apart">
    <p class="warn">{t(held.key, held.values)}</p>
    <div class="actions">
      <button onclick={() => act(() => banc.sendRushes(project))} disabled={busy || sending}>
        {t('ingest.send_rushes')}
      </button>
    </div>
  </div>
{/if}

{#if days.length === 0}
  <div class="part">
    <h2>{t('ingest.cards')}</h2>
    {@render button()}
  </div>
  {#if copying}
    <p class="warn">{t('ingest.step.starting')}</p>
  {:else if looked && !question}
    <p class="muted">{t('ingest.none')}</p>
  {/if}
  {@render laterChoice()}
{/if}
{#each days as group, index (group.day)}
  <div class="part">
    <h2>{t('ingest.cards_of_day', { day: group.day })}</h2>
    {#if index === 0}{@render button()}{/if}
  </div>
  {#if index === 0}{@render laterChoice()}{/if}
  <table>
    <tbody>
      {#each group.cards as card (id(card))}
        {const name = $derived(cardName(card))}
        {const said = $derived(cardAnswer(card, copying ? progress : null))}
        {const told = $derived(open.includes(id(card)) || said.level === 'bad')}
        {const warned = $derived(card.left_out_total > 0)}
        <tr class={{ told: told || warned || card.state === 'copying' }}>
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
            {#each cardSteps(card) as step (step.key)}
              <small class="muted">{t(step.key, step.values)}</small>
            {/each}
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
  .apart {
    margin-top: 22px;
  }
  .later {
    margin: 8px 0;
  }
  form.note {
    max-width: 560px;
    gap: 16px;
  }
  .answer small {
    display: block;
    margin-top: 3px;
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
