<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { onMount } from 'svelte';

  import {
    commands,
    CommandError,
    linkWarnings,
    silence,
    volumeWarning,
    type AgentStatus,
    type Silence,
  } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import AdminKey from './AdminKey.svelte';
  import Erase from './Erase.svelte';
  import Install from './Install.svelte';
  import Join from './Join.svelte';
  import Library from './Library.svelte';
  import Projects from './Projects.svelte';
  import Publish from './Publish.svelte';
  import RenderQueue from './RenderQueue.svelte';
  import ResolveInstaller from './ResolveInstaller.svelte';
  import ResolveSettings from './ResolveSettings.svelte';
  import Silent from './Silent.svelte';
  import Switchover from './Switchover.svelte';
  import UpdateBanner from './UpdateBanner.svelte';
  import Workstation from './Workstation.svelte';

  const banc = commands();

  let status = $state<AgentStatus | null>(null);
  // Set while the service does not answer.
  let silent = $state<Silence | null>(null);
  let silentSince = 0;
  let link = $state<string | null>(null);
  let error = $state('');
  let showAdmin = $state(false);
  let appVersion = $state('');
  let holdsAdminKey = $state(false);
  let publishWake = $state(0);
  let eraseWake = $state(0);
  let synced = $state(0);

  async function refresh() {
    error = '';
    try {
      status = await banc.status();
      silent = null;
    } catch (e) {
      if (e instanceof CommandError && e.code === 'agent_unreachable') {
        if (silent === null) {
          silentSince = Date.now();
        }
        const installed = await banc.agentInstalled().catch(() => true);
        silent = silence(installed, status?.update?.phase, Date.now() - silentSince);
      } else {
        error = errorMessage(e);
      }
    }
  }

  async function lookForAdminKey() {
    holdsAdminKey = (await banc.adminKeyStatus().catch(() => null)) !== null;
  }

  function toggleAdmin() {
    showAdmin = !showAdmin;
    // The key may have just been created or restored.
    void lookForAdminKey();
  }

  /** The web admin asked for it, maybe before this window was open. */
  async function lookForErase() {
    if (await banc.pendingErase().catch(() => false)) {
      showAdmin = false;
      eraseWake += 1;
    }
  }

  onMount(() => {
    let stop: (() => void) | undefined;
    let stopPublish: (() => void) | undefined;
    let stopErase: (() => void) | undefined;
    void (async () => {
      link = await banc.pendingLink().catch(() => null);
      appVersion = await banc.appVersion().catch(() => '');
      stop = await listen<string>('banc-link', (event) => {
        link = event.payload;
        showAdmin = false;
      });
      stopPublish = await listen('banc-publish', () => {
        showAdmin = false;
        publishWake += 1;
      });
      stopErase = await listen('banc-erase', () => void lookForErase());
      await lookForErase();
      await lookForAdminKey();
      await refresh();
    })();
    // The state shown follows the agent while the window is open.
    const timer = setInterval(refresh, 5000);
    return () => {
      clearInterval(timer);
      stop?.();
      stopPublish?.();
      stopErase?.();
    };
  });
</script>

<main>
  <h1>{t('app.name')}</h1>
  {#if error}<p role="alert">{error}</p>{/if}

  {#if status && !silent}
    <UpdateBanner {banc} {status} {appVersion} onChanged={(next) => (status = next)} />
  {/if}

  {#if showAdmin}
    <AdminKey {banc} server={status?.enrollment?.server ?? ''} />
  {:else if silent === 'missing'}
    <Install {banc} onInstalled={refresh} />
  {:else if silent}
    <Silent {banc} state={silent} onRestarted={refresh} />
  {:else if status && !status.enrollment}
    <Join {banc} {link} onJoined={(next) => ((status = next), (link = null))} />
  {:else if status?.enrollment}
    {#if holdsAdminKey && status.enrollment.connection !== 'revoked'}
      <Publish {banc} server={status.enrollment.server} wake={publishWake} />
      <Erase {banc} server={status.enrollment.server} wake={eraseWake} />
    {/if}
    {#if status.enrollment.connection !== 'revoked' && status.enrollment.machine_role !== 'depot'}
      {@const unplugged = volumeWarning(status.volume)}
      {#if unplugged}<p role="alert">{t(unplugged.key, unplugged.values)}</p>{/if}
      {#each linkWarnings(status) as warning (warning.key)}
        <p role="alert">{t(warning.key, warning.values)}</p>
      {/each}
      <Switchover {status} />
      <ResolveInstaller {banc} {status} onChanged={(next) => (status = next)} />
    {/if}
    {#if status.enrollment.connection === 'connected' && status.enrollment.machine_role !== 'depot'}
      <Projects
        {banc}
        me={status.enrollment.machine_id}
        volume={status.volume?.state ?? 'unknown'}
        mayRetire={status.enrollment.person_role !== 'colorist'}
        resolveOpen={(status.tunnel ?? 'off') === 'open'}
        onSynced={() => (synced += 1)}
      />
      <RenderQueue
        {banc}
        me={status.enrollment.machine_id}
        admin={status.enrollment.person_role === 'admin'}
        renderMachine={status.enrollment.machine_role === 'render'}
      />
    {/if}
    {#if status.enrollment.connection !== 'revoked' && status.enrollment.machine_role !== 'depot'}
      <ResolveSettings {banc} wake={synced} />
      <Library {banc} tunnel={status.tunnel ?? 'off'} onPrepared={() => (synced += 1)} />
    {/if}
    <Workstation {banc} {status} {appVersion} onChanged={(next) => (status = next)} />
    {#if status.enrollment.connection === 'revoked'}
      <Join {banc} {link} onJoined={(next) => ((status = next), (link = null))} />
    {/if}
  {:else}
    <p>{t('common.loading')}</p>
  {/if}

  <footer>
    <button class="link" onclick={toggleAdmin}>
      {showAdmin ? t('window.back') : t('adminkey.title')}
    </button>
  </footer>
</main>

<style>
  main {
    max-width: 44rem;
    margin: 1.5rem auto;
    padding: 0 1rem;
  }
  h1 {
    font-size: 1.4rem;
  }
  footer {
    margin-top: 2rem;
    text-align: right;
  }
  .link {
    background: none;
    border: none;
    color: #555;
    text-decoration: underline;
    cursor: pointer;
  }
</style>
