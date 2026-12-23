<script lang="ts">
  import { onMount } from 'svelte';

  import { consolidationGroups, originalsBlock } from '../lib/agent';
  import type { Commands, ConsolidationAnswer } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { hasMessage, t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';

  /** The session helper looks at Resolve every minute. */
  const LOOK_EVERY_MS = 60_000;
  /** Names shown for each group. */
  const MAX_NAMES = 10;

  let { banc, project, resolveOpen }: { banc: Commands; project: string; resolveOpen: boolean } =
    $props();

  let answer = $state<ConsolidationAnswer | null>(null);
  let shown = $state(false);
  let working = $state(false);
  let error = $state('');

  const listed = $derived(answer?.state === 'listed' ? answer : null);
  const block = $derived(answer?.state === 'blocked' ? originalsBlock(answer) : null);
  const files = $derived(listed?.files ?? []);
  const asked = $derived(files.filter((file) => file.stage === 'ask'));
  const refused = $derived(files.filter((file) => file.stage === 'refused'));
  const groups = $derived(listed === null ? [] : consolidationGroups(listed));

  async function work(does: () => Promise<ConsolidationAnswer>) {
    working = true;
    error = '';
    try {
      answer = await does();
    } catch (e) {
      error = errorMessage(e);
    }
    working = false;
  }

  const look = () => work(() => banc.consolidation(project));

  function toggle() {
    shown = !shown;
    if (shown) {
      void look();
    }
  }

  const decide = (source: string, agreed: boolean) =>
    work(() => banc.answerConsolidation(project, source, agreed));

  function reason(code: string): string {
    const key = `error.${code}`;
    return hasMessage(key) ? t(key) : t('error.unknown');
  }

  onMount(() => {
    void look();
    // Nothing changes while Resolve is closed.
    const timer = setInterval(() => {
      if (resolveOpen && !working) {
        void look();
      }
    }, LOOK_EVERY_MS);
    return () => clearInterval(timer);
  });
</script>

<button class="ghost" onclick={toggle} aria-expanded={shown}>{t('consolidation.title')}</button>
{#if listed?.stopped}
  {@const { why, clip, project: where } = listed.stopped}
  <p role="alert">{t(`consolidation.stopped.${why}`, { clip, project: where })}</p>
  <button onclick={() => work(() => banc.resumeConsolidation(project))} disabled={working}>
    {t('consolidation.resume')}
  </button>
{/if}
{#each asked as file (file.source)}
  <p role="alert">
    {t('consolidation.ask', { name: file.name, size: fileSize(file.bytes) })}
    <br /><small>{file.source}</small>
  </p>
  <button onclick={() => decide(file.source, true)} disabled={working}>
    {t('consolidation.copy')}
  </button>
  <button class="ghost" onclick={() => decide(file.source, false)} disabled={working}>
    {t('consolidation.leave')}
  </button>
{/each}
{#if shown}
  <div>
    <p><small>{t('consolidation.intro')}</small></p>
    {#if error}<p role="alert">{error}</p>{/if}
    {#if block}<p role="alert">{t(block.key, block.values)}</p>{/if}
    {#if listed}
      <label>
        <input
          type="checkbox"
          checked={listed.replace}
          disabled={working}
          onchange={(event) => {
            const replace = event.currentTarget.checked;
            void work(() => banc.setReplacement(project, replace));
          }}
        />
        {t('consolidation.replace')}
      </label>
      {#if listed.error}
        <p role="alert">{t('consolidation.failed', { reason: reason(listed.error) })}</p>
      {/if}
      {#if groups.length === 0 && asked.length === 0 && refused.length === 0}
        <p>{t('consolidation.empty')}</p>
      {/if}
      {#each groups as group (group.key)}
        <p>{t(group.key, { n: group.n })}</p>
        <ul>
          {#each group.names.slice(0, MAX_NAMES) as name, index (index)}<li>{name}</li>{/each}
        </ul>
        {#if group.n > MAX_NAMES}
          <p>{t('originals.more', { n: group.n - Math.min(group.names.length, MAX_NAMES) })}</p>
        {/if}
      {/each}
      {#each refused as file (file.source)}
        <p>{t('consolidation.refused', { name: file.name, size: fileSize(file.bytes) })}</p>
        <button class="ghost" onclick={() => decide(file.source, true)} disabled={working}>
          {t('consolidation.copy')}
        </button>
      {/each}
    {/if}
  </div>
{/if}

<style>
  p,
  ul {
    margin: 0.4rem 0;
    overflow-wrap: anywhere;
  }
  label {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }
</style>
