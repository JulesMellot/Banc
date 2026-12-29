<!-- The top of a page. `back`: the page it was opened from. -->
<script lang="ts">
  import type { Snippet } from 'svelte';

  import { t } from '../lib/i18n';
  import { hrefOf, type PlainPage } from '../lib/routes';

  let {
    title,
    intro,
    back,
    children,
  }: {
    title: string;
    intro?: string | undefined;
    back?: { page: PlainPage; text: string };
    /** The main action. */
    children?: Snippet;
  } = $props();
</script>

<svelte:head><title>{title} · {t('app.name')}</title></svelte:head>

{#if back}<a class="back" href={hrefOf({ page: back.page })}>← {back.text}</a>{/if}
<div class="head">
  <div>
    <h1>{title}</h1>
    {#if intro}<p>{intro}</p>{/if}
  </div>
  {@render children?.()}
</div>

<style>
  .back {
    display: inline-block;
    min-height: 24px;
    margin-bottom: 8px;
    font-weight: 400;
    color: var(--muted);
    text-decoration-color: transparent;
  }
  .back:hover {
    color: var(--fg);
  }
  .head {
    margin-bottom: 22px;
  }
</style>
