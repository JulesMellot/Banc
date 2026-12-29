<!-- The day as tracks: a line for each camera, a block for each card. -->
<script lang="ts">
  import type { Ingest } from '../lib/agent';
  import { cardName } from '../lib/cards';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import { dayTracks, glyph } from '../lib/shoot';

  let {
    cards,
    picked,
    onPick,
  }: {
    cards: Ingest[];
    /** The folder of the card shown besides those in hand. */
    picked: string | null;
    onPick: (card: Ingest) => void;
  } = $props();

  const label = (card: Ingest, atNas: boolean) => {
    const name = cardName(card);
    return t(atNas ? 'today.block' : 'today.block_not_yet', {
      card: t(name.key, name.values),
      size: fileSize(card.bytes),
    });
  };
</script>

<section>
  <h2>
    {t('today.tracks')}
    <span class="legend">
      <i class="on"></i>{t('today.full')}
      <i></i>{t('today.outline')}
    </span>
  </h2>
  {#each dayTracks(cards) as track (track.camera)}
    <div class="track">
      <span title={track.camera}>
        {track.camera.length > 2 ? track.camera : t('ingest.name_only', { camera: track.camera })}
      </span>
      <div>
        {#each track.blocks as { card, width, atNas } (`${card.started_at} ${card.folder}`)}
          {const text = $derived(label(card, atNas))}
          <button
            class={{ on: atNas }}
            style:width="{width * 100}%"
            title={text}
            aria-label={text}
            aria-pressed={picked === card.folder}
            onclick={() => onPick(card)}
          >
            {glyph(card).number || '·'}
            {#if width > 0.3}<span>{fileSize(card.bytes)}</span>{/if}
          </button>
        {/each}
      </div>
    </div>
  {/each}
</section>

<style>
  section {
    margin-top: 18px;
  }
  h2 {
    display: flex;
    flex-wrap: wrap;
    gap: 2px 14px;
    align-items: baseline;
    font-size: 15px;
  }
  .legend {
    display: inline-flex;
    flex-wrap: wrap;
    gap: 2px 6px;
    align-items: center;
    font-size: 13px;
    font-weight: 400;
    font-stretch: 100%;
    color: var(--muted);
  }
  .legend i {
    width: 20px;
    height: 13px;
    border: 1.5px solid var(--edge);
    border-radius: 3px;
  }
  .legend i + i,
  .legend i:not(.on) {
    margin-left: 8px;
  }
  .legend .on {
    background: var(--clip-a);
    border-color: var(--clip-a);
  }
  .track {
    display: grid;
    grid-template-columns: 66px minmax(0, 1fr);
    gap: 20px;
    align-items: center;
    margin-top: 5px;
  }
  .track > span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .track > div {
    display: flex;
    gap: 4px;
    min-width: 0;
    padding: 3px;
    border-radius: 7px;
    background: var(--side);
  }
  button {
    justify-content: flex-start;
    gap: 10px;
    min-width: 34px;
    min-height: 38px;
    padding: 0 9px;
    overflow: hidden;
    white-space: nowrap;
    background: none;
    border: 1.5px solid var(--edge);
    border-radius: 5px;
  }
  button span {
    font-weight: 450;
  }
  button.on {
    color: var(--on-clip);
    background: var(--clip-a);
    border-color: var(--clip-a);
  }
  button.on:hover:not(:disabled) {
    background: var(--clip-a);
    border-color: var(--fg);
  }
  button[aria-pressed='true'] {
    border-color: var(--fg);
  }
  @media (max-width: 820px) {
    .track {
      grid-template-columns: 54px minmax(0, 1fr);
      gap: 10px;
    }
    button {
      padding: 0 7px;
    }
  }
</style>
