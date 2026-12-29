<!-- A good take, and a few words for whoever edits the clip. -->
<script lang="ts">
  import { onDestroy, untrack } from 'svelte';

  import type { Commands } from '../lib/agent';
  import type { Clip } from '../lib/find';
  import { t } from '../lib/i18n';
  import { Noting, type Said } from './noting.svelte';

  let {
    banc,
    project,
    clip,
    disabled,
    onSaved,
  }: {
    banc: Commands;
    /** Its folder. */
    project: string;
    clip: Clip;
    disabled: boolean;
    onSaved: (path: string, said: Said) => void;
  } = $props();

  // Of the clip that was opened: another one has its own.
  const noting = untrack(() => {
    const { path, good, note } = clip;
    return new Noting(
      { good, note },
      (said) => banc.noteClip(project, path, said.good, said.note),
      (said) => onSaved(path, said),
    );
  });
  onDestroy(() => void noting.save());
</script>

<div class="said">
  <button class="mark" aria-pressed={noting.good} onclick={noting.mark} {disabled}>
    <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 8.5 6.5 12 13 4.5" /></svg>
    {t('find.good')}
  </button>
  <label>
    {t('find.note')}
    <textarea
      rows="2"
      maxlength="300"
      value={noting.note}
      placeholder={t('find.note_hint')}
      {disabled}
      oninput={(event) => noting.write(event.currentTarget.value)}
      onblur={() => void noting.save()}></textarea>
  </label>
  {#if noting.error}
    <p role="alert">{noting.error}</p>
  {:else if noting.waits}
    <small class="muted" role="status">{t('find.note_waits')}</small>
  {/if}
</div>

<style>
  .said {
    display: grid;
    gap: 10px;
    justify-items: start;
    margin-bottom: 16px;
  }
  .mark {
    display: inline-flex;
    align-items: center;
    gap: 7px;
  }
  .mark svg {
    width: 15px;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
    stroke-dasharray: 16;
    stroke-dashoffset: 16;
    transition: stroke-dashoffset 0.25s ease-out;
  }
  .mark[aria-pressed='true'] {
    color: var(--ok);
  }
  .mark[aria-pressed='true'] svg {
    stroke-dashoffset: 0;
  }
  label {
    display: grid;
    gap: 5px;
    width: 100%;
    font-size: 13px;
  }
  textarea {
    width: 100%;
    resize: vertical;
  }
  @media (prefers-reduced-motion: reduce) {
    .mark svg {
      transition: none;
    }
  }
</style>
