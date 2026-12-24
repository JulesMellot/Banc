<script lang="ts">
  import type { AgentStatus } from '../lib/agent';
  import { t } from '../lib/i18n';
  import { stationNotice } from '../lib/switchover';

  let { status }: { status: AgentStatus } = $props();

  const lines = $derived(stationNotice(status));
</script>

{#if lines.length > 0}
  <section aria-live="polite">
    <h2>{t('switchover.title')}</h2>
    {#each lines as line (line.key)}
      <p>{t(line.key, line.values)}</p>
    {/each}
  </section>
{/if}
