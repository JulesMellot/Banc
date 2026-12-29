<!-- Joining a team, the first time or once this machine was taken out of it.
     One button installs what is missing and joins. -->
<script lang="ts">
  import type { AgentStatus, Commands } from '../lib/agent';
  import { t } from '../lib/i18n';
  import { isLink, type Joined } from '../lib/join';
  import Fold from './Fold.svelte';
  import { Joining } from './joining.svelte';
  import StationAbout from './StationAbout.svelte';
  import StationBanc from './StationBanc.svelte';

  let {
    banc,
    status,
    missing,
    link,
    appVersion,
    busy = $bindable(),
    onLink,
    onChanged,
    onJoined,
    onRefresh,
  }: {
    banc: Commands;
    status: AgentStatus | null;
    /** The service is not installed. */
    missing: boolean;
    link: string | null;
    appVersion: string;
    busy: boolean;
    onLink: (link: string | null) => void;
    onChanged: (status: AgentStatus) => void;
    onJoined: (end: Joined) => void;
    onRefresh: () => void;
  } = $props();

  const revoked = $derived(status?.enrollment?.connection === 'revoked');

  const joining = new Joining({
    get banc() {
      return banc;
    },
    get link() {
      return link;
    },
    get busy() {
      return busy;
    },
    set busy(now) {
      busy = now;
    },
    onLink: (next) => onLink(next),
    onJoined: (end) => onJoined(end),
    onRefresh: () => onRefresh(),
  });
</script>

{#if revoked}
  <div class="note">
    <p class="bad"><strong>{t('connection.revoked')}</strong></p>
    <p>{t('join.again')}</p>
  </div>
{/if}
<h1>{t('join.title')}</h1>
{#if link && joining.summary}
  <form onsubmit={joining.join}>
    <div>
      <p>{t('join.from_link', { server: joining.summary.server })}</p>
      <p><small>{t('join.fingerprint', { fingerprint: joining.summary.fingerprint })}</small></p>
    </div>
    <label>
      {t('join.name')}
      <input
        bind:value={joining.name}
        required
        maxlength="64"
        disabled={busy}
        aria-describedby="name-hint"
      />
      <small id="name-hint">{t('join.name_hint')}</small>
    </label>
    {#if missing}<p class="muted">{t('join.install_help')}</p>{/if}
    {#if joining.error}<p role="alert">{joining.error}</p>{/if}
    <div class="actions" aria-live="polite">
      <button type="submit" class="primary" disabled={busy} aria-busy={busy}>
        {#if joining.step}
          {t(`join.step.${joining.step}`)}
        {:else if joining.error}
          {t('common.retry')}
        {:else}
          {t(missing ? 'join.install_submit' : 'join.submit')}
        {/if}
      </button>
      {#if !busy}
        <button type="button" class="link" onclick={() => onLink(null)}>{t('join.other')}</button>
      {/if}
    </div>
  </form>
{:else}
  <div class="stack ask">
    <p>{t('join.intro')}</p>
    <p class="muted">{t('join.paste_allowed')}</p>
    {#if joining.none}<p class="warn" role="status">{t('join.none')}</p>{/if}
    {#if joining.error}<p role="alert">{joining.error}</p>{/if}
    <button class="primary" onclick={joining.useCopied} disabled={busy} aria-busy={busy}>
      {t('join.copied')}
    </button>
    <button
      class="link"
      onclick={() => (joining.byHand = !joining.byHand)}
      aria-expanded={joining.byHand}
    >
      {t('join.by_hand')}
    </button>
  </div>
  {#if joining.byHand}
    <form onsubmit={joining.usePasted}>
      <label>
        {t('join.first')}
        <input bind:value={joining.first} required autocomplete="off" spellcheck="false" />
      </label>
      {#if !isLink(joining.first)}
        <label>
          {t('invites.key')}
          <input bind:value={joining.key} required autocomplete="off" spellcheck="false" />
        </label>
      {/if}
      <div><button type="submit" disabled={busy}>{t('join.continue')}</button></div>
    </form>
  {/if}
{/if}
{#if missing && !busy}
  <div class="more">
    <Fold title={t('join.repair')}>
      <div class="stack">
        <p class="muted">{t('join.repair_help')}</p>
        <button onclick={joining.repair}>{t('join.repair_submit')}</button>
      </div>
    </Fold>
  </div>
{/if}
{#if revoked && status}
  <div class="more">
    <StationBanc {banc} {status} {appVersion} {onChanged} />
    <Fold title={t('workstation.about')}><StationAbout {status} /></Fold>
  </div>
{/if}

<style>
  .note {
    margin-bottom: 28px;
  }
  form,
  .ask {
    margin-top: 10px;
  }
  .ask .primary {
    margin-top: 8px;
  }
  .more {
    margin-top: 36px;
    border-top: 1px solid var(--line);
  }
</style>
