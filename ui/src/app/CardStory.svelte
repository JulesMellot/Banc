<!-- All that Banc knows of a card, and what can still be done about it. -->
<script lang="ts">
  import type { Ingest } from '../lib/agent';
  import { cardDetail, mayMove } from '../lib/cards';
  import { t } from '../lib/i18n';
  import { whenText } from '../lib/when';
  import CardFields from './CardFields.svelte';
  import CardLeftOut from './CardLeftOut.svelte';
  import type { CardDesk } from './desk.svelte';
  import Listing from './Listing.svelte';

  let {
    desk,
    card,
    now,
    onSend,
  }: {
    desk: CardDesk;
    card: Ingest;
    now: number;
    /** What was copied here and did not leave. */
    onSend: () => void;
  } = $props();

  let day = $state(1);
  let camera = $state('A');
  const id = $derived(`${card.started_at} ${card.folder} ${card.source}`);
  const detail = $derived(cardDetail(card));
  const unpublished = $derived(card.files - card.published - (card.held ?? 0));

  function startMove() {
    desk.clear();
    desk.moving = id;
    ({ day, camera } = card);
  }
</script>

<div class="stack">
  {#if detail}<p>{t(detail.key, detail.values)}</p>{/if}
  {#if card.stopped?.path}<p><code>{card.stopped.path}</code></p>{/if}
  {#if card.changed.length > 0}
    <ul class="names">
      {#each card.changed as path (path)}<li>{path}</li>{/each}
    </ul>
  {/if}
  {#if card.state === 'waiting' && unpublished > 0 && !desk.busy}
    <div class="actions">
      <p>{t('ingest.unpublished', { n: unpublished })}</p>
      <button class="link" onclick={onSend}>{t('ingest.send')}</button>
    </div>
  {/if}
  {#if !card.loose && (card.state === 'interrupted' || card.state === 'stopped')}
    <button
      onclick={() =>
        desk.copyAs(
          { source: card.source, day: card.day, camera: card.camera },
          card.rushes_later ?? false,
        )}
      disabled={desk.busy}
    >
      {t('ingest.resume')}
    </button>
  {/if}
  <CardLeftOut {card} />
  {#if (card.unlinked_total ?? 0) > 0}
    <Listing text="ingest.unlinked" names={card.unlinked ?? []} n={card.unlinked_total} />
  {/if}
  {#if mayMove(card) && !desk.busy && !desk.sending}
    {#if desk.moving === id}
      <form
        class="note"
        onsubmit={(event) => {
          event.preventDefault();
          void desk.move(card, day, camera.trim());
        }}
      >
        <CardFields bind:day bind:camera />
        <div class="actions">
          <button type="submit">{t('ingest.move.start')}</button>
          <button type="button" class="link" onclick={() => (desk.moving = '')}>
            {t('ingest.cancel')}
          </button>
        </div>
      </form>
    {:else}
      <button class="link" onclick={startMove}>{t('ingest.move')}</button>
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

<style>
  form {
    max-width: 560px;
    gap: 16px;
  }
</style>
