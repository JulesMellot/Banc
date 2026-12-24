<!-- A line of the workstation: what it is, how it stands, what can be done. -->
<script lang="ts">
  import type { Snippet } from 'svelte';

  let {
    title,
    children,
    action,
    more,
  }: {
    title: string;
    children: Snippet;
    action?: Snippet;
    /** Below, over the whole width. */
    more?: Snippet;
  } = $props();
</script>

<section>
  <h2>{title}</h2>
  <div class="state" aria-live="polite">{@render children()}</div>
  <div class="action">{@render action?.()}</div>
  {#if more}<div class="more">{@render more()}</div>{/if}
</section>

<style>
  section {
    display: grid;
    grid-template-columns: minmax(130px, 210px) minmax(0, 1fr) auto;
    gap: 0 9px;
    align-items: baseline;
    padding: 9px 0;
    border-bottom: 1px solid var(--line);
  }
  h2 {
    font-size: 14px;
    font-weight: 600;
    font-stretch: 100%;
    line-height: inherit;
  }
  .state {
    display: grid;
    gap: 6px;
    max-width: 68ch;
  }
  .action {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 4px 14px;
    max-width: 260px;
  }
  .more {
    grid-column: 2 / -1;
  }
  .more > :global(:first-child) {
    margin-top: 10px;
  }
  /* The smallest window: what can be done goes under the state. */
  @media (max-width: 820px) {
    section {
      grid-template-columns: 110px minmax(0, 1fr);
      grid-template-rows: auto 1fr;
    }
    h2 {
      grid-row: 1 / 3;
    }
    .action {
      grid-column: 2;
      justify-content: flex-start;
      max-width: none;
    }
    .action > :global(*) {
      margin-top: 4px;
    }
  }
</style>
