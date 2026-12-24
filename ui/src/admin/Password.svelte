<!-- The admin's own password: one button, then a form. -->
<script lang="ts">
  import { api, type Admin } from '../lib/api';
  import { t, type MessageKey } from '../lib/i18n';
  import { refusal, SHORTEST } from '../lib/password';
  import type { Team } from './team.svelte';

  let {
    team,
    admin,
    withCode,
    onChanged,
  }: { team: Team; admin: Admin; withCode: boolean; onChanged: () => void } = $props();

  let open = $state(false);
  let changed = $state(false);
  let current = $state('');
  let next = $state('');
  let again = $state('');
  let code = $state('');
  let problem = $state<MessageKey | null>(null);
  let busy = $state(false);

  function show(shown: boolean) {
    open = shown;
    changed = false;
    current = next = again = code = '';
    problem = null;
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    problem = refusal(current, next, again);
    if (problem !== null) {
      return;
    }
    busy = true;
    const done = await team.attempt(() =>
      api.changePassword(current, next, withCode ? code : undefined),
    );
    busy = false;
    // A code never serves twice.
    code = '';
    if (done) {
      show(false);
      changed = true;
      onChanged();
    }
  }
</script>

<div class="stack">
  <h2>{t('password.title')}</h2>
  {#if changed}<p class="ok" role="status">{t('password.changed')}</p>{/if}
  {#if open}
    <p class="muted">{t('password.help')}</p>
    <form onsubmit={submit}>
      <!-- Tells a password manager which account this is. -->
      <input value={admin.name} autocomplete="username" readonly hidden />
      <label>
        {t('password.current')}
        <input
          type="password"
          bind:value={current}
          required
          autocomplete="current-password"
          {@attach (field) => field.focus()}
        />
      </label>
      <label>
        {t('password.new')}
        <input
          type="password"
          bind:value={next}
          required
          minlength={SHORTEST}
          autocomplete="new-password"
        />
        <small>{t('login.password_hint')}</small>
      </label>
      <label>
        {t('password.again')}
        <input type="password" bind:value={again} required autocomplete="new-password" />
      </label>
      {#if withCode}
        <label>
          {t('login.code')}
          <input
            bind:value={code}
            required
            autocomplete="one-time-code"
            maxlength="64"
            spellcheck="false"
          />
          <small>{t('login.code_hint')}</small>
        </label>
      {/if}
      {#if problem}<p role="alert">{t(problem)}</p>{/if}
      <div class="actions">
        <button type="submit" disabled={busy} aria-busy={busy}>
          {t(busy ? 'password.changing' : 'password.change')}
        </button>
        <button type="button" class="link" onclick={() => show(false)} disabled={busy}>
          {t('common.cancel')}
        </button>
      </div>
    </form>
  {:else}
    <button onclick={() => show(true)}>{t('password.change')}</button>
  {/if}
</div>

<style>
  .stack {
    margin-bottom: 32px;
  }
  form {
    width: 100%;
    max-width: 420px;
    margin-top: 6px;
  }
</style>
