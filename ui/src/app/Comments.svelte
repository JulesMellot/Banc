<!-- What people said of an export, for the timeline open in Resolve. It is
     shown first, and only a click adds it. -->
<script lang="ts">
  import type { Commands } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import { timelineBlock, timelineDone, timelineLines, toAdd } from '../lib/timeline';
  import type { TimelineAnswer, TimelineFound } from '../lib/timeline';
  import { whenText } from '../lib/when';

  let {
    banc,
    project,
    now,
    resolveOpen,
    disabled,
  }: {
    banc: Commands;
    project: string;
    now: number;
    resolveOpen: boolean;
    disabled: boolean;
  } = $props();

  let found = $state<TimelineFound | null>(null);
  let answer = $state<TimelineAnswer | null>(null);
  let chosen = $state<number | null>(null);
  let place = $state<'timeline' | 'at'>('timeline');
  let typed = $state('');
  /** What a person said of the place, for a file that does not. */
  let start = $state<string | null>(null);
  let working = $state<'looking' | 'adding' | 'removing' | null>(null);
  let error = $state('');

  const blocked = $derived(answer?.state === 'blocked' ? timelineBlock(answer) : null);
  const done = $derived(
    answer?.state === 'added' || answer?.state === 'removed' ? timelineDone(answer) : [],
  );
  const more = $derived(found === null ? null : toAdd(found));
  const something = $derived(more !== null && more.comments + more.drawings + more.updates > 0);
  const asksStart = $derived(
    found?.refused === 'start_needed' || found?.refused === 'bad_start' || start !== null,
  );

  async function work(
    what: 'looking' | 'adding' | 'removing',
    does: () => Promise<TimelineAnswer>,
  ) {
    working = what;
    error = '';
    answer = null;
    try {
      answer = await does();
      found = answer.state === 'found' ? answer : null;
      if (found) chosen = found.chosen;
    } catch (e) {
      error = errorMessage(e);
    }
    working = null;
  }

  const look = () => work('looking', () => banc.timelineReview(project, { export: chosen, start }));

  function begin() {
    chosen = null;
    start = null;
    void look();
  }

  function choose() {
    start = null;
    void look();
  }

  function say(event: SubmitEvent) {
    event.preventDefault();
    start = place === 'timeline' ? 'timeline' : typed.trim();
    void look();
  }

  function add(shown: TimelineFound) {
    const choice = { export: shown.chosen, start };
    void work('adding', () => banc.addReview(project, shown.timeline_id, choice));
  }

  const remove = (shown: TimelineFound) =>
    work('removing', () => banc.removeReview(project, shown.timeline_id));
</script>

<div class="part">
  <h2>{t('timeline.title')}</h2>
  {#if found === null}
    <button onclick={begin} disabled={disabled || working !== null || !resolveOpen}>
      {t('timeline.look')}
    </button>
  {/if}
</div>
<div class="news" aria-live="polite">
  {#if found === null && !resolveOpen}<p class="muted">{t('timeline.need_resolve')}</p>{/if}
  {#if working}<p>{t(`timeline.${working}`)}</p>{/if}
  {#if error}<p role="alert">{error}</p>{/if}
  {#if blocked}<p role="alert">{t(blocked.key, blocked.values)}</p>{/if}
  {#each done as line, index (line.key)}
    <p class={{ ok: index === 0 }}>{t(line.key, line.values)}</p>
  {/each}
</div>
{#if found}
  {const shown = $derived(found)}
  <div class="note">
    <h3>{t('originals.title', { timeline: shown.timeline })}</h3>
    {#if shown.exports.length === 0}
      <p>{t('timeline.none')}</p>
    {:else}
      <label>
        {t('timeline.export')}
        <select bind:value={chosen} onchange={choose} disabled={working !== null}>
          {#if shown.chosen === null}<option value={null}>{t('timeline.choose')}</option>{/if}
          {#each shown.exports as one (one.id)}
            <option value={one.id}>
              {t('timeline.option', {
                file: one.file,
                when: whenText(one.at, now),
                comments: one.comments,
              })}
            </option>
          {/each}
        </select>
      </label>
      {#if shown.chosen === null}<p>{t('timeline.blocked.no_export')}</p>{/if}
      {#if shown.refused}
        {const why = $derived(
          timelineBlock({ state: 'blocked', reason: shown.refused, detail: [] }),
        )}
        <p role={shown.refused === 'start_needed' ? undefined : 'alert'}>
          {t(why.key, why.values)}
        </p>
      {/if}
      {#if asksStart}
        <form onsubmit={say}>
          <label>
            {t('timeline.start')}
            <select bind:value={place}>
              <option value="timeline">{t('timeline.start.timeline')}</option>
              <option value="at">{t('timeline.start.at')}</option>
            </select>
          </label>
          {#if place === 'at'}
            <label>
              {t('timeline.start.code')}
              <input bind:value={typed} placeholder="01:00:00:00" required />
            </label>
          {/if}
          <button type="submit" disabled={working !== null}>{t('timeline.start.use')}</button>
        </form>
      {/if}
      {#if more && shown.counts}
        <p>
          <strong>
            {something
              ? t('timeline.found', { comments: more.comments, drawings: more.drawings })
              : t('timeline.all_there')}
          </strong>
        </p>
      {/if}
      {#each timelineLines(shown) as line (line.key)}
        <p class={{ warn: line.key.startsWith('timeline.doubt.') }}>{t(line.key, line.values)}</p>
      {/each}
      {#if something && more && more.drawings > 0}
        <p class="muted">{t('timeline.how')}</p>
      {/if}
    {/if}
    <div class="actions">
      {#if something}
        <button
          onclick={() => add(shown)}
          disabled={disabled || working !== null}
          aria-busy={working === 'adding'}
        >
          {t('timeline.add')}
        </button>
      {/if}
      {#if shown.markers + shown.pictures > 0}
        <button class="link" onclick={() => remove(shown)} disabled={disabled || working !== null}>
          {t('timeline.remove')}
        </button>
      {/if}
      <button class="link" onclick={() => (found = null)} disabled={working !== null}>
        {t('originals.close')}
      </button>
    </div>
  </div>
{/if}

<style>
  .news p,
  .note {
    margin-bottom: 14px;
  }
</style>
