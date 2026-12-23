<script lang="ts">
  import { untrack } from 'svelte';

  import {
    libraryMayChange,
    libraryOffered,
    nextLibraryStep,
    SILENCE_MS,
    type Commands,
    type LibraryState,
    type LibraryStep,
    type TunnelState,
  } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { hasMessage, t } from '../lib/i18n';
  import LibraryValues from './LibraryValues.svelte';

  // `onPrepared`: Resolve's preferences have something to set, or wait.
  let {
    banc,
    tunnel,
    onPrepared,
  }: { banc: Commands; tunnel: TunnelState; onPrepared: () => void } = $props();

  /** Each look starts a small program: only while something waits, and seen. */
  const AGAIN_MS = 10_000;

  let library = $state<LibraryState | null>(null);
  let error = $state('');
  let busy = $state(false);
  let showValues = $state(false);
  // Since when Resolve has been silent.
  let silentSince = $state(0);
  let lasting = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let running = false;
  let stopped = false;

  async function take(step: LibraryStep) {
    if (running) {
      return;
    }
    running = true;
    clearTimeout(timer);
    try {
      const before = library?.state;
      const next = await banc.library(step);
      if (next.prepared || (next.state === 'settings_pending' && before !== next.state)) {
        onPrepared();
      }
      const silent = next.state === 'unverified' && next.reason === 'scripting_disabled';
      silentSince = silent ? silentSince || Date.now() : 0;
      lasting = silent && Date.now() - silentSince >= SILENCE_MS;
      library = next;
      error = '';
    } catch (e) {
      error = errorMessage(e);
    }
    running = false;
    // The tunnel may have changed meanwhile, without starting a look.
    if (!libraryOffered(tunnel)) {
      library = null;
      error = '';
    }
    if (!stopped && libraryMayChange(library, tunnel)) {
      timer = setTimeout(again, AGAIN_MS);
    }
  }

  function again() {
    if (document.visibilityState === 'visible') {
      void take(nextLibraryStep(library));
    } else {
      timer = setTimeout(again, AGAIN_MS);
    }
  }

  async function act(step: LibraryStep) {
    busy = true;
    // The look in progress, if any, ends first.
    while (running) {
      await new Promise((done) => setTimeout(done, 100));
    }
    await take(step);
    busy = false;
  }

  $effect(() => {
    if (!libraryOffered(tunnel)) {
      library = null;
      error = '';
      clearTimeout(timer);
    } else {
      // Only the tunnel's state starts a new look here, not its answer.
      untrack(() => {
        if (library?.state !== 'joined') {
          void take(nextLibraryStep(library));
        }
      });
    }
  });

  $effect(() => () => {
    stopped = true;
    clearTimeout(timer);
  });
</script>

{#if tunnel === 'off' || library === null || library.state === 'off' || library.state === 'settings_pending'}
  {#if error}<p role="alert">{error}</p>{/if}
{:else if library.state === 'joined'}
  <section>
    <p>
      {t('library.joined')}
      <button class="small ghost" onclick={() => (showValues = !showValues)}>
        {showValues ? t('common.close') : t('library.show_values')}
      </button>
    </p>
    {#if showValues}<LibraryValues {banc} />{/if}
  </section>
{:else}
  <section aria-live="polite">
    <h2>{t('library.title')}</h2>
    {#if error}<p role="alert">{error}</p>{/if}
    {#if library.state === 'resolve_closed'}
      <p>{t('library.resolve_closed')}</p>
    {:else if library.state === 'volume_needed'}
      <p>{t('library.volume_needed')}</p>
    {:else if library.state === 'blocked'}
      <p role="alert">{t(`library.blocked.${library.reason}`)}</p>
    {:else if library.state === 'project_open'}
      <p>{t('library.project_open')}</p>
      <button onclick={() => act('close_project')} disabled={busy}>
        {t('library.close_project')}
      </button>
    {:else if library.state === 'project_not_saved'}
      <p role="alert">{t('library.project_not_saved')}</p>
    {:else if library.state === 'not_declared'}
      <p>{t('library.not_declared')}</p>
      <LibraryValues {banc} />
      <p><small>{t('library.detected')}</small></p>
    {:else if library.state === 'not_selected'}
      <p>{t('library.not_selected')}</p>
      <LibraryValues {banc} />
      <button onclick={() => act('when_idle')} disabled={busy}>{t('common.retry')}</button>
    {:else if library.state === 'unverified' && library.reason === 'scripting_disabled' && !lasting}
      <p>{t('library.connecting')}</p>
    {:else if library.state === 'unverified'}
      {@const why = `library.unverified.${library.reason}`}
      <p>{t('library.unverified')}</p>
      {#if hasMessage(why)}<p>{t(why)}</p>{/if}
      <LibraryValues {banc} />
      <button onclick={() => act('confirm')} disabled={busy}>{t('library.done')}</button>
    {/if}
  </section>
{/if}
