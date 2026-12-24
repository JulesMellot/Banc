<!-- A part folded away. What is inside only starts once opened. -->
<script lang="ts">
  import type { Snippet } from 'svelte';

  let { title, children }: { title: string; children: Snippet } = $props();

  let opened = $state(false);
</script>

<details ontoggle={(event) => (opened ||= event.currentTarget.open)}>
  <summary>{title}</summary>
  {#if opened}<div>{@render children()}</div>{/if}
</details>

<style>
  details {
    border-top: 1px solid var(--line);
  }
  details:last-child {
    border-bottom: 1px solid var(--line);
  }
  summary {
    padding: 9px 0;
  }
  div {
    padding: 4px 0 18px;
  }
</style>
