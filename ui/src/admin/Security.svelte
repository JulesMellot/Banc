<script lang="ts">
  import { onMount } from 'svelte';

  import { api, type Admin, type NewSecondFactor, type SecondFactor } from '../lib/api';
  import { t } from '../lib/i18n';
  import Head from './Head.svelte';
  import Password from './Password.svelte';
  import type { Team } from './team.svelte';

  let { team, admin }: { team: Team; admin: Admin } = $props();

  let factor = $state<SecondFactor | null>(null);
  let started = $state<NewSecondFactor | null>(null);
  let recoveryCodes = $state<string[]>([]);
  let password = $state('');
  let code = $state('');
  let busy = $state(false);

  async function act(action: () => Promise<void>) {
    busy = true;
    if (
      await team.attempt(async () => {
        await action();
        factor = await api.secondFactor();
      })
    ) {
      password = '';
    }
    // A code never serves twice.
    code = '';
    busy = false;
  }

  function start(event: SubmitEvent) {
    event.preventDefault();
    return act(async () => {
      started = await api.startSecondFactor(password);
    });
  }

  function enable(event: SubmitEvent) {
    event.preventDefault();
    return act(async () => {
      recoveryCodes = (await api.enableSecondFactor(code)).recovery_codes;
      started = null;
    });
  }

  function renew(event: SubmitEvent) {
    event.preventDefault();
    return act(async () => {
      recoveryCodes = (await api.renewRecoveryCodes(password, code)).recovery_codes;
    });
  }

  const disable = () => act(() => api.disableSecondFactor(password, code));

  onMount(() => act(async () => undefined));
</script>

{#snippet passwordField()}
  <label>
    {t('login.password')}
    <input type="password" bind:value={password} required autocomplete="current-password" />
  </label>
{/snippet}

{#snippet codeField()}
  <label>
    {t('login.code')}
    <input
      bind:value={code}
      required
      autocomplete="one-time-code"
      maxlength="64"
      spellcheck="false"
    />
  </label>
{/snippet}

<Head title={t('nav.security')} back={{ page: 'settings', text: t('nav.settings') }} />

{#if factor}
  <Password {team} {admin} withCode={factor.enabled} onChanged={() => act(async () => undefined)} />
{/if}

<div class="stack">
  <h2>{t('security.title')}</h2>
  <p class="muted">{t('security.intro')}</p>
  {#if recoveryCodes.length > 0}
    <h3>{t('security.codes_title')}</h3>
    <p>{t('security.codes_help')}</p>
    <ul class="plain codes" translate="no">
      {#each recoveryCodes as recoveryCode (recoveryCode)}
        <li><code>{recoveryCode}</code></li>
      {/each}
    </ul>
    <button onclick={() => (recoveryCodes = [])}>{t('security.codes_done')}</button>
  {:else if started}
    <p>{t('security.add')}</p>
    <p><a href={started.uri}>{t('security.open')}</a></p>
    <p>{t('security.secret')} <code class="secret" translate="no">{started.secret}</code></p>
    <form onsubmit={enable}>
      {@render codeField()}
      <small>{t('security.confirm')}</small>
      <div class="actions">
        <button type="submit" class="primary" disabled={busy} aria-busy={busy}>
          {t('security.enable')}
        </button>
        <button type="button" class="link" onclick={() => (started = null)} disabled={busy}>
          {t('common.cancel')}
        </button>
      </div>
    </form>
  {:else if factor?.enabled}
    <p class="ok">{t('security.on')}</p>
    <p>{t('security.left', { n: factor.recovery_codes_left })}</p>
    <p class="muted">{t('security.change')}</p>
    <form onsubmit={renew}>
      {@render passwordField()}
      {@render codeField()}
      <div class="actions">
        <button type="submit" disabled={busy} aria-busy={busy}>{t('security.renew')}</button>
        <button
          type="button"
          class="link danger"
          disabled={busy || password === '' || code === ''}
          onclick={disable}
        >
          {t('security.disable')}
        </button>
      </div>
    </form>
  {:else if factor}
    <p>{t('security.off')}</p>
    <form onsubmit={start}>
      {@render passwordField()}
      <div class="actions">
        <button type="submit" class="primary" disabled={busy} aria-busy={busy}>
          {t('security.start')}
        </button>
      </div>
    </form>
  {:else if busy}
    <p class="muted" aria-live="polite">{t('common.loading')}</p>
  {/if}
</div>

<style>
  .codes {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    gap: 6px 20px;
    width: 100%;
    max-width: 420px;
  }
  .secret {
    user-select: all;
  }
  form {
    width: 100%;
    max-width: 420px;
    margin-top: 6px;
  }
</style>
