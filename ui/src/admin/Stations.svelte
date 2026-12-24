<!-- Where each workstation stands with a software. -->
<script lang="ts">
  import type { Snippet } from 'svelte';

  import type { Machine } from '../lib/api';
  import { t } from '../lib/i18n';
  import { hrefOf } from '../lib/routes';

  let { machines, state }: { machines: Machine[]; state: Snippet<[Machine]> } = $props();
</script>

<h2 class="part">{t('software.on_stations')}</h2>
{#if machines.length === 0}
  <p class="muted">{t('software.no_station')}</p>
{:else}
  <table class="lines">
    <tbody>
      {#each machines as machine (machine.id)}
        <tr>
          <td>
            <a href={hrefOf({ page: 'machine', id: machine.id })}>{machine.name}</a>
            <span class="muted">{machine.user_name}</span>
          </td>
          <td class="n state">{@render state(machine)}</td>
        </tr>
      {/each}
    </tbody>
  </table>
{/if}

<style>
  .state {
    white-space: normal;
  }
</style>
