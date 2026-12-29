<!-- What Banc cannot know of a card: one question, before anything is copied. -->
<script lang="ts">
  import { untrack } from 'svelte';

  import type { CardQuestion } from '../lib/agent';
  import { questionText } from '../lib/cards';
  import { t } from '../lib/i18n';
  import CardFields from './CardFields.svelte';
  import type { CardDesk } from './desk.svelte';

  let {
    desk,
    asked,
    onSort,
  }: { desk: CardDesk; asked: CardQuestion; onSort: (source: string) => void } = $props();

  let day = $state(untrack(() => asked.day));
  let camera = $state(untrack(() => asked.camera));
  const text = $derived(questionText(asked));

  /** All of the question, on a small window too. Enter answers it. */
  function inSight(form: HTMLFormElement) {
    form.querySelector('input')?.focus({ preventScroll: true });
    form.scrollIntoView({ block: 'nearest' });
  }

  function sort() {
    // Read first: `asked` goes with the question.
    const { source } = asked;
    desk.giveUp();
    onSort(source);
  }
</script>

<form
  class="note"
  {@attach inSight}
  onsubmit={(event) => {
    event.preventDefault();
    desk.copyAs({ source: asked.source, day, camera: camera.trim() }, desk.later);
  }}
>
  <p>{t(text.key, text.values)}</p>
  <code>{asked.source}</code>
  {#if !asked.day_known || !asked.camera_known}
    <CardFields bind:day bind:camera asksDay={!asked.day_known} asksCamera={!asked.camera_known} />
  {/if}
  <div class="actions">
    <button type="submit">{t('ingest.start')}</button>
    {#if !asked.is_card}
      <button type="button" class="link" onclick={sort}>{t('ingest.sort')}</button>
    {/if}
    <button type="button" class="link" onclick={desk.giveUp}>{t('ingest.cancel')}</button>
  </div>
</form>

<style>
  form {
    max-width: 560px;
    margin-top: 22px;
    gap: 16px;
  }
</style>
