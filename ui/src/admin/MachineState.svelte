<!-- How a machine stands: what it needs first, or when it was last heard. -->
<script lang="ts">
  import type { Machine } from '../lib/api';
  import { presenceOf, troubles } from '../lib/home';
  import { t } from '../lib/i18n';
  import type { Team } from './team.svelte';

  let { team, machine }: { team: Team; machine: Machine } = $props();

  const presence = $derived(presenceOf(machine, team.now));
  const [trouble] = $derived(
    troubles(
      machine,
      team.grid.find((one) => one.machine_id === machine.id),
      team.safety?.machines.find((one) => one.id === machine.id),
      team.manifest?.published?.version ?? null,
    ),
  );
</script>

{#if machine.online && trouble}
  <span class={trouble.tone}>{t(trouble.text.key, trouble.text.values)}</span>
{:else}
  <span class={presence.tone}>{t(presence.text.key, presence.text.values)}</span>
  {#if trouble}
    <span class={trouble.tone}>· {t(trouble.text.key, trouble.text.values)}</span>
  {/if}
{/if}
