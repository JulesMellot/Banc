<!-- A line, then the first names it is about. -->
<script lang="ts">
  import { t, type MessageKey } from '../lib/i18n';

  const MAX_NAMES = 10;

  let {
    text,
    values = {},
    names,
    n = names.length,
  }: {
    text: MessageKey;
    values?: Record<string, string | number>;
    names: string[];
    /** More than the names, when only the first ones are known. */
    n?: number;
  } = $props();

  const shown = $derived(names.slice(0, MAX_NAMES));
</script>

<div>
  <p>{t(text, { n, ...values })}</p>
  {#if shown.length > 0}
    <ul class="names">
      {#each shown as name, index (index)}<li>{name}</li>{/each}
    </ul>
    {#if n > shown.length}
      <p class="muted">{t('originals.more', { n: n - shown.length })}</p>
    {/if}
  {/if}
</div>
