<!-- A question before something that is hard to take back. Escape says no. -->
<script lang="ts">
  import { t } from '../lib/i18n';
  import type { Asking } from './question.svelte';

  let { asking }: { asking: Asking } = $props();
</script>

{#if asking.question}
  {const question = $derived(asking.question)}
  <dialog
    aria-labelledby="ask-title"
    oncancel={(event) => (event.preventDefault(), asking.answer(false))}
    {@attach (dialog: HTMLDialogElement) => dialog.showModal()}
  >
    <h2 id="ask-title">{question.title}</h2>
    {#each question.text as paragraph, index (index)}<p>{paragraph}</p>{/each}
    <div class="actions">
      <button class={{ danger: question.danger }} onclick={() => asking.answer(true)}>
        {t(question.yes)}
      </button>
      <!-- svelte-ignore a11y_autofocus -->
      <button class="link" autofocus onclick={() => asking.answer(false)}>
        {t('common.cancel')}
      </button>
    </div>
  </dialog>
{/if}

<style>
  dialog {
    width: min(480px, calc(100vw - 32px));
    padding: 22px 24px;
    color: var(--fg);
    background: var(--bg);
    border: 1px solid var(--line);
    border-radius: var(--radius-large);
  }
  dialog::backdrop {
    background: rgb(0 0 0 / 0.45);
  }
  p {
    margin-top: 10px;
  }
  .actions {
    margin-top: 18px;
  }
</style>
