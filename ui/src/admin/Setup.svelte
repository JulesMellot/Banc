<script lang="ts">
  import { api, type Admin } from '../lib/api';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';

  let { onDone }: { onDone: (admin: Admin) => void } = $props();

  let token = $state('');
  let name = $state('');
  let password = $state('');
  let error = $state('');
  let busy = $state(false);

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    error = '';
    try {
      onDone(await api.setup(token.trim(), name, password));
    } catch (e) {
      error = errorMessage(e);
    }
    busy = false;
  }
</script>

<div class="stack">
  <h1>{t('setup.title')}</h1>
  <p class="muted">{t('setup.intro')}</p>
</div>
<form onsubmit={submit}>
  <label>
    {t('setup.token')}
    <input bind:value={token} required autocomplete="off" spellcheck="false" />
    <small>{t('setup.token_hint')}</small>
  </label>
  <label>
    {t('login.name')}
    <input bind:value={name} required autocomplete="username" spellcheck="false" />
  </label>
  <label>
    {t('login.password')}
    <input
      type="password"
      bind:value={password}
      required
      minlength="12"
      autocomplete="new-password"
    />
    <small>{t('login.password_hint')}</small>
  </label>
  {#if error}<p role="alert">{error}</p>{/if}
  <button type="submit" class="primary" disabled={busy} aria-busy={busy}>
    {t(busy ? 'setup.working' : 'setup.submit')}
  </button>
</form>

<style>
  form {
    margin-top: 24px;
  }
</style>
