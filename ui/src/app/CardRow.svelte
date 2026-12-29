<!-- A card that someone has in hand: may it be formatted, in big, then why, and
     how far each copy is. -->
<script lang="ts">
  import type { Ingest } from '../lib/agent';
  import { cardAnswer, cardName } from '../lib/cards';
  import { t } from '../lib/i18n';
  import { cardAbout, cardLanes, filled, glyph, howLong, sentIn, type Lane } from '../lib/shoot';
  import CardGlyph from './CardGlyph.svelte';
  import CardLeftOut from './CardLeftOut.svelte';
  import type { CardDesk } from './desk.svelte';
  import CardStory from './CardStory.svelte';

  const BLOCKS = 36;

  let {
    desk,
    card,
    now,
    online,
    rate,
    fresh,
    onSend,
    onShots,
  }: {
    desk: CardDesk;
    card: Ingest;
    now: number;
    online: boolean;
    /** Bytes a second that the NAS takes. */
    rate: number | null;
    /** It has just become safe. */
    fresh: boolean;
    onSend: () => void;
    onShots: () => void;
  } = $props();

  const id = $props.id();
  const progress = $derived(desk.copying && card.state === 'copying' ? desk.progress : null);
  const said = $derived(cardAnswer(card, progress));
  const about = $derived(cardAbout(card, online).map((one) => t(one.key, one.values)));
  const lanes = $derived(cardLanes(card, progress));
  const drawing = $derived(glyph(card));
  const name = $derived(cardName(card));
  let unfolded = $state(false);
  const told = $derived(unfolded || said.level === 'bad');

  function end(lane: Lane): string {
    const left = (seconds: number | null) => {
      const time = seconds === null ? null : howLong(seconds);
      return time ? t('today.left', { time: t(time.key, time.values) }) : '';
    };
    if (lane.side === 'here') {
      return card.state === 'copying' ? left(desk.left) : t('today.checked');
    }
    if (!online) return t('today.waits');
    if ((card.held ?? 0) > 0) {
      const gone = !card.proxies || card.proxies.at_depot >= card.proxies.files;
      return t(gone ? 'today.held_rushes' : 'today.held');
    }
    return left(sentIn(card, desk.cards, rate));
  }
</script>

<article class={{ fresh }} aria-labelledby={id}>
  <CardGlyph {...drawing} safe={card.state === 'safe' && !card.loose} />
  <div>
    <h2 class="sr" {id}>{t(name.key, name.values)}</h2>
    <p class={['say', said.level]} aria-live="polite">{t(said.text.key, said.text.values)}</p>
    <p class="why">
      {about.join(' ')}
      {#if said.level !== 'bad'}
        <button class="link" onclick={() => (unfolded = !unfolded)} aria-expanded={told}>
          {t(told ? 'common.close' : 'today.details')}
        </button>
      {/if}
      {#if (card.clips ?? 0) > 0 && card.state !== 'copying'}
        <button class="link" onclick={onShots}>{t('shots.of_card')}</button>
      {/if}
    </p>
    {#if lanes.length > 0}
      <div class="lanes">
        {#each lanes as lane (lane.side)}
          {const on = $derived(filled(lane.part, BLOCKS))}
          <div class={['lane', lane.side]}>
            <span>{t(lane.side === 'here' ? 'today.here' : 'today.nas')}</span>
            <span
              class="blocks"
              role="progressbar"
              aria-valuemin="0"
              aria-valuemax="100"
              aria-valuenow={Math.floor(lane.part * 100)}
              aria-label={t(lane.side === 'here' ? 'today.here' : 'today.nas')}
            >
              <!-- eslint-disable-next-line @typescript-eslint/no-unused-vars -->
              {#each { length: BLOCKS } as _, index (index)}
                <i class={{ on: index < on }}></i>
              {/each}
            </span>
            <span class="end">{end(lane)}</span>
          </div>
        {/each}
      </div>
    {/if}
    {#if told}
      <div class="story"><CardStory {desk} {card} {now} {onSend} /></div>
    {:else if card.left_out_total > 0}
      <div class="story"><CardLeftOut {card} /></div>
    {/if}
  </div>
</article>

<style>
  article {
    display: grid;
    grid-template-columns: 66px minmax(0, 1fr);
    gap: 0 20px;
    align-items: start;
    padding: 15px 0;
    border-bottom: 1px solid var(--line);
  }
  .say {
    font-size: 25px;
    font-weight: 680;
    font-stretch: 108%;
    letter-spacing: -0.012em;
    line-height: 1.12;
    text-wrap: balance;
  }
  .why {
    margin-top: 4px;
    color: var(--muted);
  }
  .why button {
    margin-left: 6px;
    color: var(--muted);
  }
  .lanes {
    display: grid;
    gap: 5px;
    margin-top: 10px;
  }
  .lane {
    display: grid;
    grid-template-columns: 34px minmax(0, 1fr) 118px;
    gap: 12px;
    align-items: center;
    font-size: 13px;
    line-height: 1;
    color: var(--muted);
  }
  .end {
    text-align: right;
    white-space: nowrap;
    color: var(--fg);
  }
  .blocks {
    display: grid;
    grid-template-columns: repeat(36, 1fr);
    gap: 2px;
    height: 13px;
  }
  .blocks i {
    border-radius: 2px;
    border: 1px solid var(--line);
  }
  .here .on {
    background: var(--clip-a);
    border-color: var(--clip-a);
  }
  .nas .on {
    background: var(--clip-b);
    border-color: var(--clip-b);
  }
  .story {
    margin-top: 12px;
  }
  @media (prefers-reduced-motion: no-preference) {
    .blocks i {
      transition: background-color 0.35s;
    }
    /* The card is let go. */
    .fresh > :global(.glyph) {
      animation: eject 0.9s cubic-bezier(0.3, 1.5, 0.5, 1);
    }
    .fresh .say {
      animation: tell 0.6s cubic-bezier(0.16, 1, 0.3, 1);
    }
    @keyframes eject {
      35% {
        transform: translateY(5px);
      }
      65% {
        transform: translateY(-12px);
      }
    }
    @keyframes tell {
      from {
        opacity: 0;
        transform: translateX(-14px);
      }
    }
  }
  @media (max-width: 820px) {
    article {
      grid-template-columns: 54px minmax(0, 1fr);
      gap: 0 14px;
      padding: 11px 0;
    }
    .say {
      font-size: 20px;
    }
    .lanes {
      margin-top: 7px;
    }
    .lane {
      grid-template-columns: 30px minmax(0, 1fr) 92px;
      gap: 8px;
    }
    .blocks {
      height: 10px;
    }
  }
</style>
