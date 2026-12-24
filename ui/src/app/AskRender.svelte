<script lang="ts">
  import { renderBlock } from '../lib/agent';
  import type { Commands, RenderAnswer } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';

  let {
    banc,
    project,
    resolveOpen,
    disabled,
  }: { banc: Commands; project: string; resolveOpen: boolean; disabled: boolean } = $props();

  let choice = $state<Extract<RenderAnswer, { state: 'choice' }> | null>(null);
  let timeline = $state('');
  let preset = $state('');
  let when = $state<'free' | 'at'>('free');
  let date = $state('');
  let where = $state<'any' | 'own'>('any');
  let working = $state<'looking' | 'sending' | null>(null);
  let answer = $state<RenderAnswer | null>(null);
  let error = $state('');

  const blocked = $derived(answer?.state === 'blocked' ? renderBlock(answer) : null);

  async function work(what: 'looking' | 'sending', does: () => Promise<RenderAnswer>) {
    working = what;
    error = '';
    answer = null;
    try {
      answer = await does();
    } catch (e) {
      error = errorMessage(e);
    }
    working = null;
  }

  async function look() {
    await work('looking', () => banc.renderChoice(project));
    if (answer?.state === 'choice') {
      choice = answer;
      timeline = choice.current ?? choice.timelines[0] ?? '';
      preset = choice.presets.includes(preset) ? preset : (choice.presets[0] ?? '');
    }
  }

  async function send(event: SubmitEvent) {
    event.preventDefault();
    // The field gives the time of this workstation.
    const notBefore = when === 'at' ? Math.floor(new Date(date).getTime() / 1000) : null;
    const ownOnly = where === 'own';
    await work('sending', () => banc.askRender(project, { timeline, preset, notBefore, ownOnly }));
    if (answer?.state === 'asked') {
      choice = null;
    }
  }
</script>

<div>
  {#if choice === null}
    <button class="ghost" onclick={look} disabled={disabled || working !== null || !resolveOpen}>
      {t('queue.ask')}
    </button>
  {/if}
  {#if working}<p aria-live="polite">{t(`queue.ask.${working}`)}</p>{/if}
  {#if error}<p role="alert">{error}</p>{/if}
  {#if blocked}<p role="alert">{t(blocked.key, blocked.values)}</p>{/if}
  {#if answer?.state === 'asked'}
    <p role="status">{t('queue.ask.done', { version: answer.version })}</p>
  {/if}
  {#if choice}
    <strong>{t('queue.ask')}</strong>
    <p><small>{t('queue.ask.intro')}</small></p>
    {#if choice.timelines.length === 0}
      <p>{t('queue.ask.no_timeline')}</p>
      <button class="ghost" onclick={() => (choice = null)}>{t('queue.ask.close')}</button>
    {:else}
      <form onsubmit={send}>
        <label>
          {t('queue.ask.timeline')}
          <select bind:value={timeline}>
            {#each choice.timelines as name, index (index)}
              <option value={name}>{name}</option>
            {/each}
          </select>
        </label>
        <label>
          {t('queue.ask.preset')}
          <select bind:value={preset}>
            {#each choice.presets as name, index (index)}
              <option value={name}>{name}</option>
            {/each}
          </select>
        </label>
        <label>
          {t('queue.ask.when')}
          <select bind:value={when}>
            <option value="free">{t('queue.ask.when.free')}</option>
            <option value="at">{t('queue.ask.when.at')}</option>
          </select>
        </label>
        {#if when === 'at'}
          <label>
            {t('queue.ask.date')}
            <input type="datetime-local" bind:value={date} required />
          </label>
        {/if}
        <label>
          {t('queue.ask.where')}
          <select bind:value={where}>
            <option value="any">{t('queue.ask.where.any')}</option>
            <option value="own">{t('queue.ask.where.own')}</option>
          </select>
        </label>
        <button type="submit" disabled={disabled || working !== null || preset === ''}>
          {t('queue.ask.send')}
        </button>
        <button
          type="button"
          class="ghost"
          onclick={() => (choice = null)}
          disabled={working !== null}
        >
          {t('queue.ask.close')}
        </button>
      </form>
      {#if where === 'any'}<p><small>{t('queue.ask.presets')}</small></p>{/if}
      <p><small>{t('queue.limits')}</small></p>
    {/if}
  {/if}
</div>

<style>
  div {
    margin: 0.75rem 0;
  }
  p {
    margin: 0.4rem 0;
    overflow-wrap: anywhere;
  }
  select {
    max-width: 100%;
  }
</style>
