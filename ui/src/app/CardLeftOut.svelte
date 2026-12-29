<!-- What was on the card and was not copied: a person checks it. -->
<script lang="ts">
  import type { Ingest } from '../lib/agent';
  import { t } from '../lib/i18n';

  let { card }: { card: Ingest } = $props();
</script>

{#if card.left_out_total > 0}
  <p class="warn">{t('ingest.left_out', { n: card.left_out_total })}</p>
  <ul class="names">
    {#each card.left_out as path (path)}<li>{path}</li>{/each}
  </ul>
{/if}
