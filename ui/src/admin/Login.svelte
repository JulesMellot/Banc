<script lang="ts">
  import { api, ApiError, type Admin } from '../lib/api';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';

  let {
    expired,
    onDone,
  }: {
    /** The session ended while someone was working. */
    expired: boolean;
    onDone: (admin: Admin) => void;
  } = $props();

  let name = $state('');
  let password = $state('');
  let code = $state('');
  // Only asked for once the password is right.
  let codeNeeded = $state(false);
  let error = $state('');
  let busy = $state(false);

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    error = '';
    try {
      onDone(await api.login(name, password, codeNeeded ? code : undefined));
    } catch (e) {
      if (e instanceof ApiError && e.code === 'code_required' && !codeNeeded) {
        codeNeeded = true;
      } else {
        error = errorMessage(e);
      }
    }
    busy = false;
  }
</script>

<div class="stack">
  <h1>{t('login.title')}</h1>
  {#if expired}<p class="muted">{t('login.expired')}</p>{/if}
</div>
<form onsubmit={submit}>
  <label>
    {t('login.name')}
    <input bind:value={name} required autocomplete="username" spellcheck="false" />
  </label>
  <label>
    {t('login.password')}
    <input type="password" bind:value={password} required autocomplete="current-password" />
  </label>
  {#if codeNeeded}
    <label>
      {t('login.code')}
      <input
        bind:value={code}
        required
        autocomplete="one-time-code"
        maxlength="64"
        spellcheck="false"
        {@attach (input: HTMLInputElement) => input.focus()}
      />
      <small>{t('login.code_hint')}</small>
    </label>
  {/if}
  {#if error}<p role="alert">{error}</p>{/if}
  <button type="submit" class="primary" disabled={busy} aria-busy={busy}>
    {t(busy ? 'login.working' : 'login.submit')}
  </button>
</form>

<style>
  form {
    margin-top: 24px;
  }
</style>
