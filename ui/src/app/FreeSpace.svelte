<!-- Some room on this workstation: the cards that are here and at the NAS, both
     proven just now. Only what is shown here is deleted, and the agent has
     each file proven again before it goes. -->
<script lang="ts">
  import { onMount } from 'svelte';

  import {
    keptGroups,
    type Commands,
    type Freed,
    type FreeFile,
    type FreePlan,
    type Ingest,
  } from '../lib/agent';
  import { cardName } from '../lib/cards';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import { filesToFree, mayLeave } from '../lib/shoot';

  let {
    banc,
    project,
    cards,
    onFreed,
    onClose,
  }: {
    banc: Commands;
    project: string;
    cards: Ingest[];
    onFreed: () => void;
    onClose: () => void;
  } = $props();

  const id = $props.id();
  let dialog = $state<HTMLDialogElement>();
  let plan = $state.raw<FreePlan | null>(null);
  let freed = $state.raw<Freed | null>(null);
  let working = $state(false);
  let error = $state('');

  const files = $derived<FreeFile[]>(plan === null ? [] : filesToFree(plan.files, cards));
  const bytes = $derived(files.reduce((sum, file) => sum + file.size, 0));
  const names = $derived(
    mayLeave(cards)
      .filter((card) => files.some((file) => file.path.startsWith(`${card.folder}/`)))
      .map((card) => cardName(card))
      .map((name) => t(name.key, name.values))
      .join(' · '),
  );

  onMount(async () => {
    dialog?.showModal();
    try {
      plan = await banc.lookAtFree(project);
    } catch (e) {
      error = errorMessage(e);
    }
  });

  async function free() {
    working = true;
    try {
      freed = await banc.freeFiles(project, files);
    } catch (e) {
      error = errorMessage(e);
    }
    working = false;
    onFreed();
  }
</script>

<dialog
  bind:this={dialog}
  aria-labelledby={id}
  onclose={onClose}
  oncancel={(event) => working && event.preventDefault()}
>
  <h1 {id}>
    {files.length > 0 && !freed
      ? t('today.free.title', { size: fileSize(bytes) })
      : t('workstation.free')}
  </h1>
  <div class="stack" aria-live="polite">
    {#if error}
      <p role="alert">{error}</p>
    {:else if freed}
      <p class="ok">{t('today.free.done', { size: fileSize(freed.bytes) })}</p>
      {#each keptGroups(freed.kept) as group (group.id)}
        <p class="warn">{t(group.key, group.values)}</p>
      {/each}
    {:else if working}
      <p>{t('today.free.working')}</p>
    {:else if plan === null}
      <p>{t('today.free.looking')}</p>
    {:else if files.length === 0}
      <p>{t('today.free.none')}</p>
    {:else}
      <p>{t('today.free.what', { cards: names })}</p>
      <p class="warn">{t('today.free.first')}</p>
    {/if}
  </div>
  <div class="actions">
    {#if files.length > 0 && !freed && !error}
      <button class="danger" onclick={free} disabled={working} aria-busy={working}>
        {t('today.free.agree')}
      </button>
    {/if}
    <button class="link" onclick={() => dialog?.close()} disabled={working}>
      {freed || error || files.length === 0 ? t('common.close') : t('ingest.cancel')}
    </button>
  </div>
</dialog>

<style>
  dialog {
    width: min(680px, 100%);
    max-width: 100%;
    max-height: 100%;
    margin: auto auto 0;
    padding: 24px 28px;
    color: inherit;
    background: var(--bg);
    border: 0;
    border-radius: var(--radius-large) var(--radius-large) 0 0;
  }
  dialog::backdrop {
    background: var(--ink-edge);
  }
  .stack {
    margin: 10px 0 20px;
  }
</style>
