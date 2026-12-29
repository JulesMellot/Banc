<!-- How the last copy ended, when there is something to say of it. -->
<script lang="ts">
  import { cardName } from '../lib/cards';
  import { reasonText } from '../lib/format';
  import { t } from '../lib/i18n';
  import type { CardDesk } from './desk.svelte';

  const MAX_PROBLEMS = 20;

  let { desk, onSend }: { desk: CardDesk; onSend: () => void } = $props();

  const answer = $derived(desk.answer);
  /** The card that was just copied. */
  const placed = $derived(
    answer?.stopped ? undefined : desk.cards.find((card) => card.folder === answer?.folder),
  );
</script>

<div class="stack" aria-live="polite">
  {#if desk.error}<p role="alert">{desk.error}</p>{/if}
  {#if desk.notCard}<p class="warn">{t('ingest.not_a_card')}</p>{/if}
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
      <button class="link" onclick={onSend} disabled={desk.busy}>{t('ingest.send')}</button>
    </p>
  {/if}
</div>

<style>
  div > :global(:first-child) {
    margin-top: 12px;
  }
</style>
