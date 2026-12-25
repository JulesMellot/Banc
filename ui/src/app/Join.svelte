<!-- Joining a team, the first time or once this machine was taken out of it.
     One button installs what is missing and joins. -->
<script lang="ts">
  import { onMount } from 'svelte';

  import { CommandError, type AgentStatus, type Commands, type LinkSummary } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import { isLink, isSpent, joinTeam, type Joined, type JoinStep } from '../lib/join';
  import Fold from './Fold.svelte';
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

  let name = $state('');
  let first = $state('');
  let key = $state('');
  let summary = $state<LinkSummary | null>(null);
  let step = $state<JoinStep | null>(null);
  let byHand = $state(false);
  let none = $state(false);
  let error = $state('');

  const revoked = $derived(status?.enrollment?.connection === 'revoked');

  onMount(async () => {
    name = await banc.hostname().catch(() => '');
  });

  $effect(() => {
    summary = null;
    if (link) {
      error = '';
      banc.readLink(link).then((value) => (summary = value), refused);
    }
  });

  /** An invitation that can never serve gives way to another one. */
  function refused(e: unknown) {
    error = errorMessage(e);
    if (e instanceof CommandError && isSpent(e.code)) {
      onLink(null);
    }
  }

  async function act(action: () => Promise<void>) {
    busy = true;
    error = '';
    none = false;
    try {
      await action();
    } catch (e) {
      refused(e);
      // The service may be there now, whatever stopped after it.
      onRefresh();
    }
    busy = false;
    step = null;
  }

  // The clipboard is read here and nowhere else.
  const useCopied = () =>
    act(async () => {
      const found = await banc.copiedInvitation();
      if (found) {
        onLink(found);
      } else {
        none = true;
        byHand = true;
      }
    });

  function usePasted(event: SubmitEvent) {
    event.preventDefault();
    void act(async () => {
      try {
        onLink(await banc.keepInvitation(first, isLink(first) ? '' : key));
      } catch (e) {
        // What was typed stays there, to be corrected.
        error = errorMessage(e);
      }
    });
  }

  function join(event: SubmitEvent) {
    event.preventDefault();
    const wish = { link: link!, name };
    void act(async () => onJoined(await joinTeam(banc, wish, (now) => (step = now))));
  }

  const repair = () =>
    act(async () => {
      await banc.installAgent();
      onRefresh();
    });
</script>

{#if revoked}
  <div class="note">
    <p class="bad"><strong>{t('connection.revoked')}</strong></p>
    <p>{t('join.again')}</p>
  </div>
{/if}
<h1>{t('join.title')}</h1>
{#if link && summary}
  <form onsubmit={join}>
    <div>
      <p>{t('join.from_link', { server: summary.server })}</p>
      <p><small>{t('join.fingerprint', { fingerprint: summary.fingerprint })}</small></p>
    </div>
    <label>
      {t('join.name')}
      <input
        bind:value={name}
        required
        maxlength="64"
        disabled={busy}
        aria-describedby="name-hint"
      />
      <small id="name-hint">{t('join.name_hint')}</small>
    </label>
    {#if missing}<p class="muted">{t('join.install_help')}</p>{/if}
    {#if error}<p role="alert">{error}</p>{/if}
    <div class="actions" aria-live="polite">
      <button type="submit" class="primary" disabled={busy} aria-busy={busy}>
        {#if step}
          {t(`join.step.${step}`)}
        {:else if error}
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
    {#if none}<p class="warn" role="status">{t('join.none')}</p>{/if}
    {#if error}<p role="alert">{error}</p>{/if}
    <button class="primary" onclick={useCopied} disabled={busy} aria-busy={busy}>
      {t('join.copied')}
    </button>
    <button class="link" onclick={() => (byHand = !byHand)} aria-expanded={byHand}>
      {t('join.by_hand')}
    </button>
  </div>
  {#if byHand}
    <form onsubmit={usePasted}>
      <label>
        {t('join.first')}
        <input bind:value={first} required autocomplete="off" spellcheck="false" />
      </label>
      {#if !isLink(first)}
        <label>
          {t('invites.key')}
          <input bind:value={key} required autocomplete="off" spellcheck="false" />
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
        <button onclick={repair}>{t('join.repair_submit')}</button>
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
