<script lang="ts">
  import { onMount } from 'svelte';

  import { api, type NewSecondFactor, type SecondFactor } from '../lib/api';
  import { t } from '../lib/i18n';

  let { attempt }: { attempt: (action: () => Promise<void>) => Promise<boolean> } = $props();

  let factor = $state<SecondFactor | null>(null);
  let started = $state<NewSecondFactor | null>(null);
  let recoveryCodes = $state<string[]>([]);
  let password = $state('');
  let code = $state('');
  let busy = $state(false);

  async function act(action: () => Promise<void>) {
    busy = true;
    if (
      await attempt(async () => {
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

<section>
  <h2>{t('security.title')}</h2>
  <p>{t('security.intro')}</p>

  {#if recoveryCodes.length > 0}
    <h3>{t('security.codes_title')}</h3>
    <p>{t('security.codes_help')}</p>
    <ul translate="no">
      {#each recoveryCodes as recoveryCode (recoveryCode)}
        <li><code>{recoveryCode}</code></li>
      {/each}
    </ul>
    <button onclick={() => (recoveryCodes = [])}>{t('security.codes_done')}</button>
  {:else if started}
    <p>{t('security.add')}</p>
    <p><a href={started.uri}>{t('security.open')}</a></p>
    <p>{t('security.secret')} <code class="secret" translate="no">{started.secret}</code></p>
    <p>{t('security.confirm')}</p>
    <form onsubmit={enable}>
      {@render codeField()}
      <button type="submit" disabled={busy}>{t('security.enable')}</button>
    </form>
  {:else if factor?.enabled}
    <p>{t('security.on', { left: factor.recovery_codes_left })}</p>
    <p>{t('security.change')}</p>
    <form onsubmit={renew}>
      {@render passwordField()}
      {@render codeField()}
      <button type="submit" disabled={busy}>{t('security.renew')}</button>
      <button
        type="button"
        class="ghost"
        disabled={busy || password === '' || code === ''}
        onclick={disable}
      >
        {t('security.disable')}
      </button>
    </form>
  {:else if factor}
    <p>{t('security.off')}</p>
    <form onsubmit={start}>
      {@render passwordField()}
      <button type="submit" disabled={busy}>{t('security.start')}</button>
    </form>
  {/if}
</section>

<style>
  ul {
    list-style: none;
    padding: 0;
    columns: 2;
    max-width: 26rem;
  }
  li {
    padding: 0.2rem 0;
  }
  .secret {
    overflow-wrap: anywhere;
  }
</style>
