<!-- The plugins and fonts of the team. The list opens by itself when one of
     them needs a person. -->
<script lang="ts">
  import type { AgentStatus, Commands } from '../lib/agent';
  import type { WorkstationReport } from '../lib/api';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import { foundKey, stateKey } from '../lib/manifest';
  import Row from './Row.svelte';

  let {
    banc,
    packages,
    onChanged,
  }: {
    banc: Commands;
    packages: WorkstationReport;
    onChanged: (next: AgentStatus) => void;
  } = $props();

  let error = $state('');
  let open = $state(false);
  let busy = $state(false);

  const items = $derived(packages.packages);
  const toDo = $derived(items.filter((item) => item.state === 'failed' || item.state === 'manual'));
  const waiting = $derived(items.filter((item) => item.state === 'pending').length);
  const listed = $derived(open ? items : toDo);

  async function confirmManual(id: string) {
    busy = true;
    error = '';
    try {
      onChanged(await banc.confirmManual(id));
    } catch (e) {
      error = errorMessage(e);
    }
    busy = false;
  }

  const colors: Record<string, string> = { installed: 'ok', failed: 'bad', manual: 'warn' };
</script>

<Row title={t('workstation.packages')}>
  {#if packages.refused}<p role="alert">{t('workstation.packages_refused')}</p>{/if}
  {#if error}<p role="alert">{error}</p>{/if}
  <p class={toDo.length > 0 ? 'warn' : ''}>
    {#if items.length === 0}
      {t('workstation.packages_none')}
    {:else if toDo.length > 0}
      {t('workstation.packages_todo', { n: toDo.length })}
    {:else if waiting > 0}
      {t('workstation.packages_waiting', { n: waiting })}
    {:else}
      {t('workstation.packages_done')}
    {/if}
  </p>
  {#snippet action()}
    {#if items.length > toDo.length}
      <button class="link" onclick={() => (open = !open)} aria-expanded={open}>
        {open ? t('common.close') : t('workstation.packages_all')}
      </button>
    {/if}
  {/snippet}
  {#snippet more()}
    {#if listed.length > 0}
      <table>
        <tbody>
          {#each listed as item (item.id)}
            {const found = $derived(foundKey(item.found))}
            <tr>
              <td>
                <strong>{item.id}</strong>
                {#if item.version}<span class="muted">{item.version}</span>{/if}
              </td>
              <td>
                {#if item.state !== 'unavailable' || !found}
                  <p class={colors[item.state] ?? 'muted'}>
                    {t(stateKey(item.state, item.found))}
                  </p>
                {/if}
                {#if found}<p>{t(found)}</p>{/if}
                {#if item.error}<p class="muted">{item.error}</p>{/if}
                {#if item.instructions}
                  <p>{item.instructions}</p>
                  {#if item.found === 'missing'}
                    <p class="muted">{t('package_found.missing')}</p>
                  {/if}
                {/if}
              </td>
              <td class="n">
                {#if item.instructions}
                  <button onclick={() => confirmManual(item.id)} disabled={busy}>
                    {t('workstation.manual_done')}
                  </button>
                {/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
  {/snippet}
</Row>
