<!-- The shared library of the team in Resolve. -->
<script lang="ts">
  import { libraryOffered, type Commands } from '../lib/agent';
  import { hasMessage, t } from '../lib/i18n';
  import LibraryValues from './LibraryValues.svelte';
  import Row from './Row.svelte';
  import type { Library } from './setup.svelte';

  let { banc, library }: { banc: Commands; library: Library } = $props();

  let shown = $state(false);
  const value = $derived(library.value);
  const where = $derived(value?.state ?? null);
  const connecting = $derived(
    value?.state === 'unverified' && value.reason === 'scripting_disabled' && !library.silent,
  );
  /** The four values to paste in Resolve. */
  const byHand = $derived(
    where === 'not_declared' || where === 'not_selected' || (where === 'unverified' && !connecting),
  );
</script>

<Row title={t('workstation.library')}>
  {#if library.error}<p role="alert">{library.error}</p>{/if}
  {#if !libraryOffered(library.tunnel) || where === 'off'}
    <p class="muted">{t('workstation.library_none')}</p>
  {:else if value === null || value.state === 'off' || value.state === 'settings_pending'}
    <p class="muted">{t('library.waiting')}</p>
  {:else if value.state === 'joined'}
    <p>{t('workstation.library_ready')}</p>
  {:else if value.state === 'resolve_closed'}
    <p class="muted">{t('library.resolve_closed')}</p>
  {:else if value.state === 'blocked'}
    <p class="bad">{t(`library.blocked.${value.reason}`)}</p>
  {:else if value.state === 'unverified'}
    {#if connecting}
      <p class="muted">{t('library.connecting')}</p>
    {:else}
      {const why = $derived(`library.unverified.${value.reason}`)}
      <p class="warn">{t('library.unverified')}</p>
      {#if hasMessage(why)}<p>{t(why)}</p>{/if}
    {/if}
  {:else}
    <p class="warn">{t(`library.${value.state}`)}</p>
  {/if}
  {#snippet action()}
    {#if where === 'joined'}
      <button class="link" onclick={() => (shown = !shown)} aria-expanded={shown}>
        {shown ? t('common.close') : t('library.show_values')}
      </button>
    {:else if where === 'project_open'}
      <button onclick={() => library.act('close_project')} disabled={library.busy}>
        {t('library.close_project')}
      </button>
    {:else if where === 'not_selected'}
      <button onclick={() => library.act('when_idle')} disabled={library.busy}>
        {t('common.retry')}
      </button>
    {:else if where === 'unverified' && !connecting}
      <button onclick={() => library.act('confirm')} disabled={library.busy}>
        {t('library.done')}
      </button>
    {/if}
  {/snippet}
  {#snippet more()}
    {#if byHand || (shown && where === 'joined')}<LibraryValues {banc} />{/if}
    {#if where === 'not_declared'}<p class="muted">{t('library.detected')}</p>{/if}
  {/snippet}
</Row>
