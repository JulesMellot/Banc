<!-- What waits to be published. The web only asks: a person signs in Banc. -->
<script lang="ts">
  import { onMount } from 'svelte';

  import { t } from '../lib/i18n';
  import { changes, changeText } from '../lib/software';
  import type { Team } from './team.svelte';

  let { team, waits }: { team: Team; waits: boolean } = $props();

  /** The signature is given elsewhere: the bar leaves once it is there. */
  const LOOK_EVERY_MS = 5000;
  const SHOWN = 4;
  let opened = $state(false);

  const list = $derived(team.manifest ? changes(team.manifest) : []);
  const names = $derived(
    list
      .slice(0, SHOWN)
      .map(changeText)
      .map(({ key, values }) => t(key, values))
      .join(', '),
  );

  function publish() {
    opened = true;
    // The application takes over: it reads the draft, shows it and signs it.
    window.location.href = 'banc://publish';
  }

  onMount(() => {
    const timer = setInterval(() => {
      if (opened && list.length > 0 && document.visibilityState === 'visible' && !team.busy) {
        void team.follow();
      }
    }, LOOK_EVERY_MS);
    return () => clearInterval(timer);
  });
</script>

{#if list.length > 0}
  <div class="note" aria-live="polite">
    <div>
      <strong>{t('software.to_publish', { n: list.length })}</strong>
      <p>
        {names}{#if list.length > SHOWN}
          {t('software.and_more', { n: list.length - SHOWN })}{/if}.
        {#if !team.hasKey}
          {t('software.no_key')}
        {:else if waits}
          {t('software.waits')}
        {:else if opened}
          {t('packages.saved')}
        {:else}
          {t('software.sign')}
        {/if}
      </p>
    </div>
    <button class="primary" onclick={publish} disabled={waits || !team.hasKey}>
      {t('software.publish')}
    </button>
  </div>
{/if}
