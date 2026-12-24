<!-- The key that signs what Banc installs on the workstations. -->
<script lang="ts">
  import { onMount } from 'svelte';

  import type { Commands, KeyInfo, NewKey } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';

  let { banc, server: initialServer }: { banc: Commands; server: string } = $props();

  let held = $state<KeyInfo | null>(null);
  let loaded = $state(false);
  let created = $state<NewKey | null>(null);
  let lastGroup = $state('');
  let restoring = $state(false);
  let recoveryCode = $state('');
  // The enrolled server, once, as a starting value the admin can change.
  let server = $state('');
  let name = $state('');
  let password = $state('');
  let code = $state('');
  let replace = $state(false);
  let registered = $state(false);
  let error = $state('');
  let busy = $state(false);

  onMount(async () => {
    server = initialServer;
    try {
      held = await banc.adminKeyStatus();
    } catch (e) {
      error = errorMessage(e);
    }
    loaded = true;
  });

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

  const generate = () =>
    act(async () => {
      created = await banc.adminKeyGenerate();
    });

  const confirm = (event: SubmitEvent) => {
    event.preventDefault();
    return act(async () => {
      held = await banc.adminKeyConfirm(lastGroup);
      created = null;
    });
  };

  const restore = (event: SubmitEvent) => {
    event.preventDefault();
    return act(async () => {
      held = await banc.adminKeyRestore(recoveryCode);
      restoring = false;
      recoveryCode = '';
    });
  };

  const register = (event: SubmitEvent) => {
    event.preventDefault();
    return act(async () => {
      await banc.adminKeyRegister(server, name, password, code, replace);
      password = '';
      code = '';
      registered = true;
    });
  };
</script>

<h1>{t('adminkey.title')}</h1>
<div class="stack page">
  {#if error}<p role="alert">{error}</p>{/if}

  {#if !loaded}
    <p class="muted">{t('common.loading')}</p>
  {:else if created}
    <p>{t('adminkey.write_down')}</p>
    <p class="code"><code>{created.recovery_code}</code></p>
    <form onsubmit={confirm}>
      <label>
        {t('adminkey.confirm_label')}
        <input
          bind:value={lastGroup}
          required
          autocomplete="off"
          maxlength="5"
          spellcheck="false"
        />
      </label>
      <div>
        <button type="submit" class="primary" disabled={busy}>{t('adminkey.confirm')}</button>
      </div>
    </form>
  {:else if held}
    <p>{t('adminkey.held', { fingerprint: held.fingerprint })}</p>
    <h2>{t('adminkey.register_title')}</h2>
    <p class="muted">{t('adminkey.register_intro')}</p>
    <form onsubmit={register}>
      <label>
        {t('invites.server')}
        <input bind:value={server} required placeholder="https://banc.example.com" />
      </label>
      <label>{t('login.name')} <input bind:value={name} required autocomplete="username" /></label>
      <label>
        {t('login.password')}
        <input type="password" bind:value={password} required autocomplete="current-password" />
      </label>
      <label>
        {t('login.code_optional')}
        <input bind:value={code} autocomplete="one-time-code" maxlength="64" spellcheck="false" />
      </label>
      <label class="check">
        <input type="checkbox" bind:checked={replace} />
        {t('adminkey.replace')}
      </label>
      {#if registered}<p class="ok">{t('adminkey.registered')}</p>{/if}
      <div>
        <button type="submit" class="primary" disabled={busy}>{t('adminkey.register')}</button>
      </div>
    </form>
  {:else if restoring}
    <form onsubmit={restore}>
      <label>
        {t('adminkey.recovery_code')}
        <textarea bind:value={recoveryCode} required rows="3" spellcheck="false"></textarea>
      </label>
      <div class="actions">
        <button type="submit" class="primary" disabled={busy}>{t('adminkey.restore')}</button>
        <button type="button" class="link" onclick={() => (restoring = false)}>
          {t('window.back')}
        </button>
      </div>
    </form>
  {:else}
    <p class="muted">{t('adminkey.none_here')}</p>
    <div class="actions">
      <button class="primary" onclick={generate} disabled={busy}>{t('adminkey.create')}</button>
      <button onclick={() => (restoring = true)} disabled={busy}>{t('adminkey.restore')}</button>
    </div>
  {/if}
</div>

<style>
  .page {
    gap: 14px;
    margin-top: 10px;
  }
  h2 {
    margin-top: 12px;
  }
  form {
    width: 420px;
  }
  .code {
    padding: 14px 16px;
    font-size: 17px;
    line-height: 1.7;
    background: var(--raised);
    border-radius: var(--radius);
    user-select: all;
  }
</style>
