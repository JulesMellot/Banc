<!-- The camera cards copied into a project. Each has one plain answer: may it
     be formatted or not. -->
<script lang="ts">
  import { onMount, untrack } from 'svelte';

  import type { Commands, Ingest } from '../lib/agent';
  import { cardAnswer, cardDays, cardName, cardSteps, heldBack } from '../lib/cards';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import CardAsk from './CardAsk.svelte';
  import CardLater from './CardLater.svelte';
  import CardLeftOut from './CardLeftOut.svelte';
  import CardNews from './CardNews.svelte';
  import { CardDesk } from './desk.svelte';
  import CardStory from './CardStory.svelte';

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

  const desk = untrack(
    () =>
      new CardDesk(banc, project, {
        shown: () => shown,
        withDisk: (then) => withDisk(then),
        onSort: (source) => onSort(source),
        onPublished: () => onPublished(),
      }),
  );
  /** The cards whose story is unfolded. */
  let open = $state<string[]>([]);

  const days = $derived(cardDays(desk.cards));
  const held = $derived(heldBack(desk.cards));

  const id = (card: Ingest) => `${card.started_at} ${card.folder} ${card.source}`;
  const toggle = (card: Ingest) =>
    (open = open.includes(id(card)) ? open.filter((one) => one !== id(card)) : [...open, id(card)]);

  $effect(() => {
    void copies;
    if (shown) {
      untrack(() => void desk.look());
    }
  });

  onMount(() => desk.follow());
</script>

{#snippet button()}
  <button
    class={{ primary: main }}
    onclick={desk.choose}
    disabled={desk.busy || desk.sending}
    aria-busy={desk.copying}
  >
    {t('ingest.open')}
  </button>
{/snippet}

<CardNews {desk} {onSend} />

{#if desk.question && !desk.busy}
  {#key desk.question}<CardAsk {desk} asked={desk.question} {onSort} />{/key}
{/if}

{#if held}
  <div class="note apart">
    <p class="warn">{t(held.key, held.values)}</p>
    <div class="actions">
      <button onclick={desk.sendRushes} disabled={desk.busy || desk.sending}>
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
  {#if desk.copying || desk.reading}
    <p class="warn">{t('ingest.step.starting')}</p>
  {:else if desk.looked && !desk.question}
    <p class="muted">{t('ingest.none')}</p>
  {/if}
  <CardLater {desk} />
{/if}
{#each days as group, index (group.day)}
  <div class="part">
    <h2>{t('ingest.cards_of_day', { day: group.day })}</h2>
    {#if index === 0}{@render button()}{/if}
  </div>
  {#if index === 0}<CardLater {desk} />{/if}
  <table>
    <tbody>
      {#each group.cards as card (id(card))}
        {const name = $derived(cardName(card))}
        {const said = $derived(cardAnswer(card, desk.copying ? desk.progress : null))}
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
                {#if desk.copying && desk.progress}
                  {t(`ingest.step.${desk.progress.step}`, { ...desk.progress.progress })}<br />
                {/if}
                {t('ingest.background')}
              </p>
            </td>
          </tr>
        {:else if told}
          <tr class="more"><td colspan="3"><CardStory {desk} {card} {now} {onSend} /></td></tr>
        {:else if warned}
          <tr class="more">
            <td colspan="3"><div class="stack"><CardLeftOut {card} /></div></td>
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
  .answer small {
    display: block;
    margin-top: 3px;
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
