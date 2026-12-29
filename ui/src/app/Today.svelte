<!-- The shoot of the day, for a camera assistant: one button that copies the
     cards, and for each card one answer that is read from afar. -->
<script lang="ts">
  import type { Commands, Ingest } from '../lib/agent';
  import type { Project } from '../lib/api';
  import { heldBack, type Answer } from '../lib/cards';
  import { t, type MessageKey } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import {
    dayBefore,
    howLong,
    inHand,
    isSlow,
    offersFreeing,
    QUEUED,
    READING,
    room,
    secondsFor,
    shootDay,
    toSend,
  } from '../lib/shoot';
  import { dateText } from '../lib/when';
  import CardAsk from './CardAsk.svelte';
  import CardGlyph from './CardGlyph.svelte';
  import CardLater from './CardLater.svelte';
  import CardNews from './CardNews.svelte';
  import CardRow from './CardRow.svelte';
  import type { CardDesk } from './desk.svelte';
  import DayTracks from './DayTracks.svelte';
  import DiskChoice from './DiskChoice.svelte';
  import FreeSpace from './FreeSpace.svelte';
  import type { Projects } from './projects.svelte';

  let {
    banc,
    projects,
    project,
    desk,
    online,
    rate,
    fresh,
    freeing = $bindable(),
    onChoose,
    onSort,
    onShots,
  }: {
    banc: Commands;
    projects: Projects;
    project: Project;
    desk: CardDesk;
    online: boolean;
    rate: number | null;
    /** The folders of the cards that have just become safe. */
    fresh: string[];
    freeing: boolean;
    onChoose: (project: number) => void;
    onSort: (source: string) => void;
    /** The clips of a card, to look at them. */
    onShots: (card: Ingest) => void;
  } = $props();

  const now = $derived(projects.now);
  const today = $derived(shootDay(desk.cards, now));
  const hand = $derived(inHand(desk.cards, today));
  /** Another card of the day, to see where it stands. */
  let picked = $state<string | null>(null);
  const shown = $derived([
    ...hand,
    ...today.cards.filter((card) => card.folder === picked && !hand.includes(card)),
  ]);
  const empty = $derived(shown.length === 0 && desk.queue.length === 0 && !desk.busy);
  const before = $derived(dayBefore(desk.cards, today.day));

  const left = $derived(desk.cards.reduce((sum, card) => sum + toSend(card), 0));
  const seconds = $derived(secondsFor(left, rate));
  const time = $derived(seconds === null ? null : howLong(seconds));
  const slow = $derived(online && (desk.later || isSlow(desk.cards, rate)));
  const held = $derived(heldBack(desk.cards));
  const space = $derived(projects.space);
  const fits = $derived(room(space, today.cards));
  const offers = $derived(offersFreeing(fits, desk.cards));
  const key = (card: Ingest) => `${card.started_at} ${card.folder}`;
  const send = () => void projects.sync(project);
</script>

{#snippet unread(name: string, said: Answer, why: MessageKey)}
  <article>
    <CardGlyph name="?" number="" />
    <div>
      <p class={['say', said.level]}>{t(said.text.key)}</p>
      <p class="muted">{name}. {t(why)}</p>
    </div>
  </article>
{/snippet}

{#snippet copy()}
  <button
    class="primary big"
    onclick={desk.start}
    disabled={desk.reading || desk.sending || projects.volume === 'missing'}
    aria-busy={desk.reading}
  >
    {desk.reading ? t('ingest.step.starting') : t('ingest.open')}
  </button>
{/snippet}

{#snippet where()}
  {#if projects.active.length > 1}
    <select
      aria-label={t('today.project')}
      value={project.id}
      onchange={(event) => onChoose(Number(event.currentTarget.value))}
    >
      {#each projects.active as one (one.id)}
        <option value={one.id}>{one.title ?? one.name}</option>
      {/each}
    </select>
    <span>{dateText(now)}</span>
  {:else}
    <span>{t('today.line', { project: project.title ?? project.name })}</span>
    <span>{dateText(now)}</span>
  {/if}
{/snippet}

{#snippet asked()}
  {#if projects.choice?.project === project.id}
    <div class="note apart">
      <DiskChoice
        {banc}
        list={projects.choice.list}
        onReady={projects.onDisk}
        onCancel={() => (projects.choice = null)}
      />
    </div>
  {/if}
  {#if projects.failure[project.id]}
    <p class="apart" role="alert">{projects.failure[project.id]}</p>
  {/if}
  {#if desk.lost}<p class="apart" role="alert">{t('today.lost')}</p>{/if}
  <CardNews {desk} onSend={send} />
  {#if desk.known.length > 0}
    <div class="note told">
      <p>{t('today.known', { n: desk.known.length })}</p>
      <button onclick={desk.choose}>{t('today.other')}</button>
    </div>
  {/if}
  {#if desk.question && !desk.busy}
    {#key desk.question}<CardAsk {desk} asked={desk.question} {onSort} />{/key}
  {/if}
{/snippet}

{#if empty && desk.looked && !desk.lost}
  <div class="none">
    <div>
      <h1>{t('today.day', { day: today.day })}</h1>
      <p class="where">{@render where()}</p>
      <p>{t('today.none')}</p>
      {@render copy()}
      {@render asked()}
      <p class="muted">
        {#if space}{t('today.space', { free: fileSize(space.available) })}.{/if}
        {#if before}{t(before.key, before.values)}{/if}
      </p>
    </div>
    <svg viewBox="0 0 66 84" aria-hidden="true">
      <path d="M7 1h38l20 19v57a6 6 0 0 1-6 6H7a6 6 0 0 1-6-6V7a6 6 0 0 1 6-6z" />
    </svg>
  </div>
{:else}
  <header>
    <div>
      <h1>{t('today.day', { day: today.day })}</h1>
      <p class="where">{@render where()}</p>
    </div>
    {@render copy()}
  </header>

  {@render asked()}
  {#if !online}
    <div class="note told">
      <p><b>{t('today.offline')}</b> {t('today.offline_text')}</p>
    </div>
  {:else if held}
    <div class="note told">
      <p>{t(held.key, held.values)}</p>
      <button onclick={desk.sendRushes} disabled={desk.busy || desk.sending}>
        {t('ingest.send_rushes')}
      </button>
    </div>
  {/if}
  {#if slow}
    <div class="note told">
      {#if time && !desk.later}
        <p>
          <b>{t('today.slow')}</b>
          {t('today.slow_text', { time: t(time.key, time.values) })}
        </p>
      {/if}
      <div>
        <p class="muted">{t('today.slow_next')}</p>
        <CardLater {desk} />
      </div>
    </div>
  {/if}

  <div class="sums">
    {#if online && left > 0}
      <span>
        {#if time}
          <b>{t('today.rate', { rate: fileSize(rate ?? 0) })}</b>,
          {t('today.rate_time', { time: t(time.key, time.values) })}
        {:else}
          {t('today.rate_waits')}
        {/if}
      </span>
    {:else if online && !held && !desk.copying && desk.queue.length === 0 && desk.cards.length > 0 && hand.every( (card) => ['safe', 'freed'].includes(card.state) )}
      <span>{t('today.all_there')}</span>
    {/if}
    {#if space}
      <span>
        <b>{t('today.space', { free: fileSize(space.available) })}</b>{#if fits !== null},
          {t('today.room', { n: fits })}{/if}
      </span>
    {/if}
    {#if offers}
      <button onclick={() => (freeing = true)}>{t('workstation.free')}</button>
    {/if}
  </div>

  {#if desk.halted && desk.queue.length > 0}
    <div class="note told">
      <p>{t('today.halted', { n: desk.queue.length })}</p>
      <button onclick={desk.goOn} disabled={desk.busy}>{t('today.go_on')}</button>
    </div>
  {/if}
  <div class="hand">
    {#each desk.queue as card (card.source)}{@render unread(
        card.name,
        QUEUED,
        'today.queued_why',
      )}{/each}
    {#if desk.copying && !desk.cards.some((card) => card.state === 'copying')}
      {@render unread(desk.current, READING, 'today.leave_in')}
    {/if}
    {#each shown as card (key(card))}
      <CardRow
        {desk}
        {card}
        {now}
        {online}
        {rate}
        fresh={fresh.includes(card.folder)}
        onSend={send}
        onShots={() => onShots(card)}
      />
    {/each}
  </div>

  {#if today.cards.length > 0}
    <DayTracks
      cards={today.cards}
      {picked}
      onPick={(card) => (picked = picked === card.folder ? null : card.folder)}
    />
  {/if}
{/if}

{#if freeing}
  <FreeSpace
    {banc}
    project={project.name}
    cards={desk.cards}
    onFreed={() => {
      void desk.look();
      void projects.load();
    }}
    onClose={() => (freeing = false)}
  />
{/if}

<style>
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 20px;
  }
  header > div {
    min-width: 0;
  }
  h1 {
    font-size: 38px;
    font-weight: 680;
    font-stretch: 116%;
    letter-spacing: -0.02em;
    line-height: 1.05;
    white-space: nowrap;
  }
  .where {
    display: flex;
    flex-wrap: wrap;
    gap: 2px 5px;
    align-items: center;
    margin-top: 4px;
    color: var(--muted);
  }
  /* A name that can be changed, not a form. */
  .where select {
    width: auto;
    max-width: 260px;
    min-height: 28px;
    padding: 2px 30px 2px 0;
    font-weight: 600;
    text-overflow: ellipsis;
    background-color: transparent;
    border-color: transparent;
  }
  .where select:hover {
    border-color: var(--edge);
  }
  .big {
    flex: none;
    min-height: 58px;
    padding: 12px 26px;
    font-size: 18px;
    font-weight: 680;
    font-stretch: 108%;
  }
  .apart {
    margin-top: 16px;
  }
  .told {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 10px 20px;
    margin-top: 16px;
  }
  .sums {
    display: flex;
    flex-wrap: wrap;
    gap: 8px 34px;
    align-items: baseline;
    margin: 16px 0 6px;
    color: var(--muted);
  }
  .sums b {
    color: var(--fg);
  }
  .hand {
    margin-top: 8px;
  }
  article {
    display: grid;
    grid-template-columns: 66px minmax(0, 1fr);
    gap: 0 20px;
    align-items: center;
    padding: 15px 0;
    border-bottom: 1px solid var(--line);
  }
  .say {
    font-size: 25px;
    font-weight: 680;
    font-stretch: 108%;
    line-height: 1.12;
  }
  .none {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 20px 40px;
    align-items: center;
    min-height: 100%;
  }
  .none h1 {
    font-size: 54px;
  }
  .none p:not(.where, .muted, [role='alert']) {
    max-width: 36ch;
    margin-top: 14px;
    font-size: 17px;
    color: var(--muted);
  }
  .none .big {
    min-height: 72px;
    margin: 26px 0 20px;
    padding: 14px 34px;
    font-size: 22px;
  }
  svg {
    width: 210px;
    overflow: visible;
  }
  path {
    fill: none;
    stroke: var(--edge);
    stroke-width: 0.7;
    stroke-dasharray: 2.4 2;
  }
  @media (max-width: 820px) {
    header {
      gap: 12px;
    }
    h1 {
      font-size: 29px;
    }
    .big {
      min-height: 52px;
      padding: 10px 18px;
      font-size: 16px;
    }
    .sums {
      gap: 2px 22px;
      margin: 10px 0 2px;
    }
    .say {
      font-size: 20px;
    }
    article {
      grid-template-columns: 54px minmax(0, 1fr);
      gap: 0 14px;
      padding: 11px 0;
    }
    .none h1 {
      font-size: 38px;
    }
    .none .big {
      min-height: 60px;
      margin: 18px 0 14px;
      font-size: 18px;
    }
    .none p:not(.where, .muted, [role='alert']) {
      margin-top: 10px;
      font-size: 15px;
    }
    svg {
      width: 130px;
    }
  }
</style>
