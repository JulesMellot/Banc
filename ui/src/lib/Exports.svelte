<!--
  The exports of a project: what the team has, with the timeline, the author
  and the date. The window also passes `renders`: the renders of this
  workstation that the team does not have.
-->
<script lang="ts">
  import { renderGroups, type RenderList } from './agent';
  import { exportsOf, HISTORY_PAGE, type FileSummary } from './api';
  import type { FileSource } from './Files.svelte';
  import { errorMessage, relativeTime } from './format';
  import { hasMessage, t } from './i18n';
  import { fileSize } from './manifest';

  /** Names shown for each group. */
  const MAX_NAMES = 10;

  let {
    files,
    renders = null,
    now,
  }: {
    files: FileSource['files'];
    renders?: (() => Promise<RenderList>) | null;
    now: number;
  } = $props();

  let shown = $state(false);
  let exports = $state<FileSummary[]>([]);
  /** Where the next page starts. */
  let next = $state<number | null>(null);
  let here = $state<RenderList | null>(null);
  let working = $state(false);
  let error = $state('');
  const groups = $derived(renderGroups(here?.renders ?? []));

  async function list(before: number | null) {
    working = true;
    error = '';
    try {
      if (before === null && renders !== null) {
        here = await renders();
      }
      const page = await files('Exports/', false, before);
      exports = [...(before === null ? [] : exports), ...exportsOf(page)];
      next = page.length === HISTORY_PAGE ? (page.at(-1)?.change ?? null) : null;
    } catch (e) {
      error = errorMessage(e);
    }
    working = false;
  }

  function toggle() {
    shown = !shown;
    if (shown) {
      void list(null);
    }
  }

  function reason(code: string): string {
    const key = `error.${code}`;
    return hasMessage(key) ? t(key) : t('error.unknown');
  }
</script>

<button class="ghost" onclick={toggle} aria-expanded={shown} disabled={working}>
  {t('renders.title')}
</button>
{#if shown}
  <div>
    {#if renders}<p><small>{t('renders.intro')}</small></p>{/if}
    {#if error}<p role="alert">{error}</p>{/if}
    {#if here?.error}
      <p role="alert">{t('renders.failed', { reason: reason(here.error) })}</p>
    {/if}
    {#each groups as group (group.key)}
      <p>{t(group.key, { n: group.renders.length })}</p>
      <ul>
        {#each group.renders.slice(0, MAX_NAMES) as render, index (index)}
          <li>{render.name}<br /><small>{render.folder}</small></li>
        {/each}
      </ul>
      {#if group.renders.length > MAX_NAMES}
        <p>{t('originals.more', { n: group.renders.length - MAX_NAMES })}</p>
      {/if}
    {/each}
    {#if working}
      <p aria-live="polite">{t('history.working.list')}</p>
    {:else if exports.length === 0 && next === null && !error}
      <p>{t('renders.none')}</p>
    {/if}
    <ul>
      {#each exports as file (file.path)}
        <li>
          <strong>{file.path.slice('Exports/'.length)}</strong>
          <br />
          <small>
            {#if file.timeline}{t('renders.timeline', { timeline: file.timeline })}{/if}
            {file.user
              ? t('renders.by', {
                  user: file.user,
                  machine: file.machine,
                  when: relativeTime(file.published_at, now),
                })
              : t('renders.by_unknown', { when: relativeTime(file.published_at, now) })}
            {fileSize(file.size)}.
          </small>
        </li>
      {/each}
    </ul>
    {#if next !== null}
      <button class="ghost" onclick={() => list(next)} disabled={working}>
        {t('renders.more')}
      </button>
    {/if}
  </div>
{/if}

<style>
  p,
  ul {
    margin: 0.4rem 0;
    overflow-wrap: anywhere;
  }
</style>
