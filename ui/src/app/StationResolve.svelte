<!-- Resolve on this workstation: its version, its installer, the next change. -->
<script lang="ts">
  import { resolveNotice, type AgentStatus, type Commands } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import { stationNotice } from '../lib/switchover';
  import Row from './Row.svelte';

  let {
    banc,
    status,
    onChanged,
  }: { banc: Commands; status: AgentStatus; onChanged: (next: AgentStatus) => void } = $props();

  const notice = $derived(resolveNotice(status));
  const change = $derived(stationNotice(status));
  const resolve = $derived(status.inventory.resolve);
  const right = $derived(
    status.packages?.resolve_required != null && !status.packages.resolve_mismatch,
  );
  let busy = $state(false);
  let error = $state('');

  async function act(action: () => Promise<void>) {
    busy = true;
    error = '';
    try {
      await action();
    } catch (e) {
      error = errorMessage(e);
    }
    busy = false;
  }

  const install = () => act(async () => onChanged(await banc.installResolve()));
  // The service reads the whole file again first.
  const open = () => act(() => banc.openResolveInstaller());
</script>

<Row title={t('workstation.resolve')}>
  {#if resolve && !notice}
    <p>
      {t(right ? 'workstation.resolve_right' : 'workstation.resolve_found', {
        version: resolve.version,
      })}
    </p>
  {:else if !resolve && !notice}
    <p>{t('workstation.resolve_missing')}</p>
  {/if}
  {#if notice}
    {#each notice.lines as line, index (line.key)}
      <p class={index === 0 ? 'warn' : ''}>{t(line.key, line.values)}</p>
    {/each}
    {#if notice.percent !== null}
      <progress max="100" value={notice.percent} aria-label={t('resolve_installer.title')}
      ></progress>
    {/if}
  {/if}
  {#each change as line (line.key)}<p>{t(line.key, line.values)}</p>{/each}
  {#if error}<p role="alert">{error}</p>{/if}
  {#snippet action()}
    {#if notice?.action}
      <button class="link" onclick={install} disabled={busy}>{t(notice.action)}</button>
    {/if}
    {#if notice?.byHand}
      <button class="link" onclick={open} disabled={busy} aria-busy={busy}>
        {t(busy ? 'resolve_installer.opening' : 'resolve_installer.open')}
      </button>
    {/if}
  {/snippet}
</Row>
