<!-- What was said of this version, in the order of the video. -->
<script lang="ts">
  import { LONGEST_TEXT, type Comment, type Thread } from '../lib/comments';
  import { timeCode } from '../lib/frames';
  import { t } from '../lib/i18n';
  import type { Version } from '../lib/player';
  import { whenText } from '../lib/when';

  let {
    threads,
    version,
    now,
    team,
    writable,
    open = $bindable(null),
    onopen,
    onanswer,
    ondone,
    onremove,
  }: {
    threads: Thread[];
    version: Version;
    now: number;
    /** The team reads: it says what is done. */
    team: boolean;
    writable: boolean;
    open: number | null;
    onopen: (thread: Thread) => void;
    /** Whether it was sent. */
    onanswer: (thread: Thread, text: string) => Promise<boolean>;
    ondone: (thread: Thread) => Promise<void>;
    onremove: (comment: Comment) => Promise<void>;
  } = $props();

  let answering = $state<number | null>(null);
  let answer = $state('');
  let removing = $state<number | null>(null);
  let busy = $state(false);
  let list = $state<HTMLElement>();

  async function act(action: () => Promise<unknown>) {
    busy = true;
    await action();
    busy = false;
  }

  /** Someone who clicked "Répondre" is about to type. */
  const ready = (field: HTMLTextAreaElement) => field.focus();

  const send = (thread: Thread) =>
    act(async () => {
      if (await onanswer(thread, answer)) {
        answering = null;
        answer = '';
      }
    });

  /** The first click asks, the second one does it. */
  function remove(comment: Comment) {
    if (removing !== comment.id) {
      removing = comment.id;
      return;
    }
    removing = null;
    void act(() => onremove(comment));
  }

  $effect(() => {
    if (open === null) return;
    list?.querySelector(`[data-id="${open}"]`)?.scrollIntoView({ block: 'nearest' });
  });
</script>

{#snippet said(one: Comment)}
  <p class="who">
    <strong class={{ team: one.team }}>{one.name || t('review.team')}</strong>
    <span class="muted">{whenText(one.at, now)}</span>
  </p>
  {#if one.text}<p class="text">{one.text}</p>{/if}
{/snippet}

{#snippet away(one: Comment)}
  {#if one.removable}
    <button
      class={['link', { danger: removing === one.id }]}
      disabled={busy}
      onclick={() => remove(one)}
    >
      {t(removing === one.id ? 'review.remove_yes' : 'review.remove')}
    </button>
  {/if}
{/snippet}

{#if threads.length === 0}
  <p class="muted none">{t('review.comments_none')}</p>
{:else}
  <ol bind:this={list}>
    {#each threads as thread (thread.id)}
      <li class={{ open: open === thread.id, done: thread.done }} data-id={thread.id}>
        <p class="place">
          <button class="link" onclick={() => onopen(thread)}>
            {timeCode(thread.frame, version)}
          </button>
          {#if thread.drawing}<span class="muted">{t('review.drawn')}</span>{/if}
          {#if thread.done}<span class="ok">{t('review.done')}</span>{/if}
        </p>
        {@render said(thread)}
        {#each thread.answers as one (one.id)}
          <div class="answer">
            {@render said(one)}
            <div class="acts">{@render away(one)}</div>
          </div>
        {/each}
        {#if answering === thread.id}
          <form
            onsubmit={(event) => {
              event.preventDefault();
              void send(thread);
            }}
          >
            <textarea
              bind:value={answer}
              maxlength={LONGEST_TEXT}
              aria-label={t('review.answer_text')}
              placeholder={t('review.answer_text')}
              required
              {@attach ready}></textarea>
            <div class="acts">
              <button disabled={busy || answer.trim() === ''}>{t('review.send')}</button>
              <button type="button" class="link" onclick={() => (answering = null)}>
                {t('review.cancel')}
              </button>
            </div>
          </form>
        {:else}
          <div class="acts">
            {#if writable}
              <button
                class="link"
                onclick={() => {
                  answering = thread.id;
                  answer = '';
                }}
              >
                {t('review.answer')}
              </button>
            {/if}
            {#if team}
              <button class="link" disabled={busy} onclick={() => act(() => ondone(thread))}>
                {t(thread.done ? 'review.mark_undone' : 'review.mark_done')}
              </button>
            {/if}
            {@render away(thread)}
          </div>
        {/if}
      </li>
    {/each}
  </ol>
{/if}

<style>
  .none {
    padding: 14px;
  }
  ol {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    gap: 6px;
    padding: 12px 14px;
    border-bottom: 1px solid var(--line);
  }
  li.open {
    background: var(--raised);
  }
  li.done .text {
    color: var(--muted);
  }
  .place,
  .who {
    display: flex;
    flex-wrap: wrap;
    gap: 2px 10px;
    align-items: baseline;
  }
  .text {
    white-space: pre-wrap;
  }
  .team {
    color: var(--accent);
  }
  .answer {
    display: grid;
    gap: 4px;
    margin-left: 14px;
    padding-top: 6px;
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 16px;
    align-items: center;
  }
  .acts:empty {
    display: none;
  }
  form {
    gap: 8px;
    max-width: none;
  }
</style>
