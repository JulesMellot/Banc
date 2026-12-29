<script lang="ts">
  import Language from '../lib/Language.svelte';
  import { onMount } from 'svelte';

  import './admin.css';

  import { api, ApiError, type Admin as AdminAccount, type Info } from '../lib/api';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import Login from './Login.svelte';
  import Setup from './Setup.svelte';
  import Shell from './Shell.svelte';

  let info = $state<Info | null>(null);
  let admin = $state<AdminAccount | null>(null);
  let loading = $state(true);
  let expired = $state(false);
  let error = $state('');

  async function load() {
    loading = true;
    error = '';
    try {
      info = await api.info();
      if (!info.setup_required) {
        admin = await api.me().catch((e: unknown) => {
          if (e instanceof ApiError && e.status === 401) {
            return null;
          }
          throw e;
        });
      }
    } catch (e) {
      error = errorMessage(e);
    }
    loading = false;
  }

  function signedIn(account: AdminAccount) {
    admin = account;
    expired = false;
    if (info) {
      info.setup_required = false;
    }
  }

  async function logout() {
    await api.logout().catch(() => undefined);
    admin = null;
  }

  function lost() {
    admin = null;
    expired = true;
  }

  onMount(load);
</script>

{#if admin && !loading && !error}
  <Shell {admin} onLogout={logout} onSessionExpired={lost} />
{:else}
  <main>
    <div class="brand"><Language />{t('app.name')}</div>
    {#if loading && !error}
      <p class="muted" aria-live="polite">{t('common.loading')}</p>
    {:else if error}
      <div class="stack">
        <h1>{t('admin.unreachable')}</h1>
        {#if error !== t('error.network')}<p>{error}</p>{/if}
        <p class="muted">{t('admin.unreachable_help')}</p>
        <button onclick={load}>{t('common.retry')}</button>
      </div>
    {:else if info?.setup_required}
      <Setup onDone={signedIn} />
    {:else}
      <Login {expired} onDone={signedIn} />
    {/if}
  </main>
{/if}

<style>
  main {
    max-width: 420px;
    margin: 0 auto;
    padding: clamp(24px, 14vh, 140px) 20px 32px;
  }
  .brand {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-direction: row-reverse;
    margin-bottom: 30px;
    font-size: 16px;
    font-weight: 700;
    font-stretch: 118%;
  }
</style>
