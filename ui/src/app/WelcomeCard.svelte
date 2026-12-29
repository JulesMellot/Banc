<!-- The last scene of the first launch: a card to try with. It teaches the one
     thing that can lose rushes, with the words of a real card. Nothing is
     copied, and the screen says so. -->
<script lang="ts">
  import { onMount } from 'svelte';

  import { t } from '../lib/i18n';
  import { trial, type Trial } from '../lib/stage';
  import type { Painter } from './painter';

  let { painter, onEnter }: { painter: Painter; onEnter: () => void } = $props();

  let now = $state<Trial | null>(null);
  let timer: ReturnType<typeof setInterval> | undefined;

  function copy() {
    if (now !== null) return;
    const start = performance.now();
    now = trial(0);
    painter.copy();
    timer = setInterval(() => {
      now = trial((performance.now() - start) / 1000);
      if (now.state === 'safe') {
        clearInterval(timer);
        painter.tellSafe();
      }
    }, 60);
  }

  onMount(() => {
    painter.label = 'CARD_01';
    painter.tracks = [t('window.station'), t('welcome.nas')];
    painter.onDrop = copy;
    return () => clearInterval(timer);
  });
</script>

<h1
  tabindex="-1"
  class="answer"
  class:ok={now?.state === 'safe'}
  class:bad={now !== null && now.state !== 'safe'}
>
  {#if now === null}
    {t('welcome.card')}
  {:else if now.state === 'copying'}
    {t('ingest.answer.copying', { percent: now.percent })}
  {:else}
    {t(`ingest.answer.${now.state}`)}
  {/if}
</h1>
<p>
  {#if now === null}
    {t('welcome.card_try')}
  {:else if now.state === 'safe'}
    {t('welcome.card_safe')}
  {:else}
    {t('welcome.card_copying')}
  {/if}
</p>
<div class="actions">
  {#if now === null}
    <button class="primary" onclick={copy}>{t('ingest.open')}</button>
  {:else}
    <button class="primary" onclick={onEnter} disabled={now.state !== 'safe'}>
      {t('welcome.enter')}
    </button>
  {/if}
</div>
<p><small>{t('welcome.card_trial')}</small></p>
