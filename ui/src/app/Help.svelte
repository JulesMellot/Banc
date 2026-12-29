<!-- A longer explanation, for who asks the question. -->
<script lang="ts">
  import type { Snippet } from 'svelte';

  let { question, children }: { question: string; children: Snippet } = $props();
</script>

<details>
  <summary>{question}</summary>
  <div class="stack muted">{@render children()}</div>
</details>

<style>
  summary {
    width: fit-content;
    padding: 3px 0;
    font-weight: 400;
    color: var(--muted);
  }
  summary:hover {
    color: var(--fg);
  }
  div {
    padding-top: 4px;
  }
</style>
