<!-- A part shown on request: what is inside only starts then. -->
<script lang="ts">
  import type { Snippet } from 'svelte';

  let { title, children }: { title: string; children: Snippet } = $props();

  let shown = $state(false);
</script>

<button class="ghost" onclick={() => (shown = !shown)} aria-expanded={shown}>{title}</button>
{#if shown}<div>{@render children()}</div>{/if}

<style>
  div {
    padding: 8px 0 14px;
  }
</style>
