<script lang="ts">
  import { isOlder, type AgentStatus, type Commands } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';

  let {
    banc,
    status,
    appVersion,
    onChanged,
  }: {
    banc: Commands;
    status: AgentStatus;
    appVersion: string;
    onChanged: (next: AgentStatus) => void;
  } = $props();

  const update = $derived(status.update ?? null);
  const version = $derived(update?.version ?? '');
  const running = $derived(
    update?.phase === 'downloading' ||
      update?.phase === 'waiting_for_resolve' ||
      update?.phase === 'installing',
  );
  // This window was open during the update: it still is the old program.
  const old = $derived(appVersion !== '' && isOlder(appVersion, status.version));

  let busy = $state(false);
  let error = $state('');

  async function install() {
    busy = true;
    error = '';
    try {
      onChanged(await banc.installUpdate());
    } catch (e) {
      error = errorMessage(e);
    }
    busy = false;
  }
</script>

{#if update?.phase === 'available'}
  <div class="banner accent" aria-live="polite">
    <p>
      <strong>{t('update.available', { version })}</strong><br />
      <small>{t('update.available_detail')}</small>
    </p>
    <button class="primary" onclick={install} disabled={busy}>{t('update.install')}</button>
    {#if error}<p role="alert">{error}</p>{/if}
  </div>
{:else if update && running}
  <div class="banner accent" aria-live="polite">
    <p>{t(`update.${update.phase}`, { version })}</p>
  </div>
{:else if old}
  <div class="banner" aria-live="polite">
    <p>{t('update.reopen_detail', { version: status.version })}</p>
    <button class="primary" onclick={() => banc.reopen()}>{t('update.reopen')}</button>
  </div>
{/if}
