<!-- The first launch again, over the window, which goes on under it. It keeps
     what it shows for itself and forgets it at the end. -->
<script lang="ts">
  import { t } from '../lib/i18n';
  import { rehearsal } from '../lib/replay';
  import Welcome from './Welcome.svelte';

  let { onLeave }: { onLeave: () => void } = $props();

  const banc = rehearsal();
  let link = $state<string | null>(null);
  let arrived = $state<string | null>(null);
  let busy = $state(false);

  let dialog: HTMLDialogElement;
  /** Closed first: the focus goes back to where the person was. */
  function leave() {
    dialog.close();
    onLeave();
  }
</script>

<dialog
  aria-label={t('replay.title')}
  oncancel={(event) => (event.preventDefault(), leave())}
  bind:this={dialog}
  {@attach (dialog: HTMLDialogElement) => dialog.showModal()}
>
  <Welcome
    {banc}
    missing={arrived === null}
    {link}
    {arrived}
    opened={false}
    trial
    bind:busy
    onLink={(next) => (link = next)}
    onJoined={({ status }) => (arrived = status.enrollment?.name ?? '')}
    onEnter={leave}
    onQuit={leave}
  />
</dialog>

<style>
  dialog {
    width: 100vw;
    max-width: none;
    height: 100vh;
    max-height: none;
    padding: 0;
    overflow: hidden;
    color: var(--fg);
    background: transparent;
    border: 0;
  }
  /* At the end, the clips fall into place on the window itself. */
  dialog::backdrop {
    background: transparent;
  }
</style>
