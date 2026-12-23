<script lang="ts">
  import { resolveNotice, type AgentStatus, type Commands } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';

  let {
    banc,
    status,
    onChanged,
  }: {
    banc: Commands;
    status: AgentStatus;
    onChanged: (next: AgentStatus) => void;
  } = $props();

  const notice = $derived(resolveNotice(status));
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

{#if notice}
  <section>
    <h2>{t('resolve_installer.title')}</h2>
    {#each notice.lines as line (line.key)}
      <p>{t(line.key, line.values)}</p>
    {/each}
    {#if notice.percent !== null}
      <progress max="100" value={notice.percent} aria-label={t('resolve_installer.title')}
      ></progress>
    {/if}
    {#if error}<p role="alert">{error}</p>{/if}
    {#if notice.action}
      <button onclick={install} disabled={busy}>{t(notice.action)}</button>
    {/if}
    {#if notice.byHand}
      <button onclick={open} disabled={busy}>
        {t(busy ? 'resolve_installer.opening' : 'resolve_installer.open')}
      </button>
    {/if}
  </section>
{/if}

<style>
  progress {
    width: 100%;
  }
</style>
