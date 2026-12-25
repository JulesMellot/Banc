<!-- A new comment, on the picture that is on the screen. -->
<script lang="ts">
  import { LONGEST_NAME, LONGEST_TEXT } from '../lib/comments';
  import type { Ink, Stroke, Tool } from '../lib/drawing';
  import { timeCode } from '../lib/frames';
  import { t } from '../lib/i18n';
  import type { Version } from '../lib/player';
  import Tools from './Tools.svelte';

  let {
    version,
    frame,
    at,
    team,
    text = $bindable(),
    name = $bindable(),
    strokes = $bindable(),
    drawing = $bindable(),
    tool = $bindable(),
    ink = $bindable(),
    field = $bindable(),
    onstart,
    onback,
    onsend,
  }: {
    version: Version;
    /** On the screen now. */
    frame: number;
    /** Of the comment: it stays where it began. */
    at: number;
    team: boolean;
    text: string;
    name: string;
    strokes: Stroke[];
    drawing: boolean;
    tool: Tool;
    ink: Ink;
    field: HTMLTextAreaElement | undefined;
    onstart: () => void;
    onback: () => void;
    onsend: () => Promise<void>;
  } = $props();

  let busy = $state(false);
  const ready = $derived(
    (text.trim() !== '' || strokes.length > 0) && (team || name.trim() !== ''),
  );

  async function send() {
    if (!ready || busy) return;
    busy = true;
    await onsend();
    busy = false;
  }
</script>

<form
  onsubmit={(event) => {
    event.preventDefault();
    void send();
  }}
>
  <p class="place">
    <strong>{t('review.comment_here', { code: timeCode(at, version) })}</strong>
    {#if at !== frame}
      <button type="button" class="link" onclick={onback}>
        {t('review.comment_go')}
      </button>
    {/if}
  </p>
  {#if !team}
    <input
      type="text"
      bind:value={name}
      maxlength={LONGEST_NAME}
      autocomplete="name"
      aria-label={t('review.name')}
      placeholder={t('review.name')}
    />
  {/if}
  <textarea
    bind:value={text}
    bind:this={field}
    maxlength={LONGEST_TEXT}
    aria-label={t('review.text')}
    placeholder={t('review.text_hint')}
    onfocus={onstart}
    onkeydown={(event) => {
      if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) void send();
      if (event.key === 'Escape') event.currentTarget.blur();
    }}></textarea>
  {#if drawing}<Tools bind:tool bind:ink bind:strokes />{/if}
  <div class="acts">
    <button class="primary" disabled={!ready || busy} aria-busy={busy}>
      {t(busy ? 'review.sending' : 'review.send')}
    </button>
    <button
      type="button"
      onclick={() => {
        drawing = !drawing;
        if (drawing) onstart();
      }}
    >
      {t(drawing ? 'review.draw_stop' : 'review.draw')}
    </button>
  </div>
</form>

<style>
  form {
    gap: 10px;
    max-width: none;
    padding: 12px 14px;
    border-bottom: 1px solid var(--line);
  }
  .place,
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 14px;
    align-items: center;
  }
</style>
