<script lang="ts">
  import { inWindow } from './lib/agent';

  // Each interface comes alone, with its own styles.
  const shown = inWindow() ? import('./app/Window.svelte') : import('./admin/Admin.svelte');
</script>

{#await shown then { default: Shown }}
  <Shown />
{/await}
