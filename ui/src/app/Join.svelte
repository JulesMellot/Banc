<!-- Joining a team, the first time or once this machine was taken out of it. -->
<script lang="ts">
  import { onMount } from 'svelte';

  import type { AgentStatus, Commands, LinkSummary } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import Fold from './Fold.svelte';
  import StationAbout from './StationAbout.svelte';
  import StationBanc from './StationBanc.svelte';

  let {
    banc,
    status,
    link,
    appVersion,
    onChanged,
    onJoined,
  }: {
    banc: Commands;
    status: AgentStatus;
    link: string | null;
    appVersion: string;
    onChanged: (status: AgentStatus) => void;
    onJoined: (status: AgentStatus) => void;
  } = $props();

  let name = $state('');
  let server = $state('');
  let key = $state('');
  let summary = $state<LinkSummary | null>(null);
  let error = $state('');
  let busy = $state(false);

  const revoked = $derived(status.enrollment?.connection === 'revoked');

  onMount(async () => {
    name = await banc.hostname().catch(() => '');
  });

  $effect(() => {
    summary = null;
    error = '';
    if (link) {
      banc.readLink(link).then(
        (value) => (summary = value),
        (e: unknown) => (error = errorMessage(e)),
      );
    }
  });

  async function join(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    error = '';
    try {
      const next =
        link && summary
          ? await banc.enrollWithLink(link, name)
          : await banc.enrollWithKey(server, key, name);
      onJoined(next);
    } catch (e) {
      error = errorMessage(e);
    }
    busy = false;
  }
</script>

{#if revoked}
  <div class="note">
    <p class="bad"><strong>{t('connection.revoked')}</strong></p>
    <p>{t('join.again')}</p>
  </div>
{/if}
<h1>{t('join.title')}</h1>
<form onsubmit={join}>
  {#if link && summary}
    <div>
      <p>{t('join.from_link', { server: summary.server })}</p>
      <p><small>{t('join.fingerprint', { fingerprint: summary.fingerprint })}</small></p>
    </div>
  {:else}
    <p class="muted">{t('join.intro')}</p>
    <label>
      {t('invites.server')}
      <input
        bind:value={server}
        required
        placeholder="https://banc.example.com"
        spellcheck="false"
      />
    </label>
    <label>
      {t('join.key')}
      <input bind:value={key} required autocomplete="off" spellcheck="false" />
    </label>
  {/if}
  <label>
    {t('join.name')}
    <input bind:value={name} required maxlength="64" aria-describedby="name-hint" />
    <small id="name-hint">{t('join.name_hint')}</small>
  </label>
  {#if error}<p role="alert">{error}</p>{/if}
  <div>
    <button type="submit" class="primary" disabled={busy} aria-busy={busy}>
      {busy ? t('join.busy') : t('join.submit')}
    </button>
  </div>
</form>
{#if revoked}
  <div class="about">
    <StationBanc {banc} {status} {appVersion} {onChanged} />
    <Fold title={t('workstation.about')}><StationAbout {status} /></Fold>
  </div>
{/if}

<style>
  .note {
    margin-bottom: 28px;
  }
  form {
    margin-top: 10px;
  }
  .about {
    margin-top: 36px;
    border-top: 1px solid var(--line);
  }
</style>
