<!--
  The exports of a project: what the team has, with the timeline, the author
  and the date. The window also passes `renders`: the renders of this
  workstation that the team does not have.
-->
<script lang="ts">
  import { untrack, type Snippet } from 'svelte';

  import { renderGroups, type RenderList } from './agent';
  import { exportsOf, HISTORY_PAGE, type FileSummary } from './api';
  import type { FileSource } from './Files.svelte';
  import { errorMessage, reasonText } from './format';
  import { t } from './i18n';
  import { fileSize } from './manifest';
  import { whenText } from './when';

  /** Names shown for each group. */
  const MAX_NAMES = 10;

  let {
    files,
    renders = null,
    now,
    shown = true,
    action,
  }: {
    files: FileSource['files'];
    renders?: (() => Promise<RenderList>) | null;
    now: number;
    /** Read again each time it comes back on the screen. */
    shown?: boolean;
    /** What the web admin does with an export. */
    action?: Snippet<[FileSummary]>;
  } = $props();

  let exports = $state<FileSummary[]>([]);
  /** Where the next page starts. */
  let next = $state<number | null>(null);
  let here = $state<RenderList | null>(null);
  let working = $state(false);
  let error = $state('');
  const groups = $derived(renderGroups(here?.renders ?? []));

  async function list(before: number | null) {
    if (working) {
      return;
    }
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

  $effect(() => {
    if (shown) {
      untrack(() => void list(null));
    }
  });
</script>

<div class="exports">
  {#if error}
    <p role="alert">
      {error}
      <button class="link" onclick={() => list(null)}>{t('common.retry')}</button>
    </p>
  {/if}
  {#if exports.length > 0}
    <table>
      <thead class="sr">
        <tr>
          <th>{t('renders.column.name')}</th>
          <th>{t('renders.column.by')}</th>
          <th>{t('media.size')}</th>
          {#if action}<th>{t('links.share')}</th>{/if}
        </tr>
      </thead>
      <tbody>
        {#each exports as file (file.path)}
          {@const when = whenText(file.published_at, now)}
          <tr>
            <td>
              <strong>{file.path.slice('Exports/'.length)}</strong>
              {#if file.timeline}
                <br /><small>{t('renders.timeline', { timeline: file.timeline })}</small>
              {/if}
            </td>
            <td
              class="muted"
              title={file.machine ? t('renders.by_title', { machine: file.machine }) : undefined}
            >
              {file.user
                ? t('renders.by', { user: file.user, when })
                : t('renders.by_unknown', { when })}
            </td>
            <td class="size muted">{fileSize(file.size)}</td>
            {#if action}<td class="size">{@render action(file)}</td>{/if}
          </tr>
        {/each}
      </tbody>
    </table>
  {:else if working}
    <p class="muted" aria-live="polite">{t('history.working.list')}</p>
  {:else if next === null && !error}
    <p class="muted">{t('renders.none')}</p>
  {/if}
  {#if next !== null}
    <button class="link" onclick={() => list(next)} disabled={working}>{t('renders.more')}</button>
  {/if}

  {#if here?.error}
    <p role="alert">{t('renders.failed', { reason: reasonText(here.error) })}</p>
  {/if}
  {#each groups as group (group.key)}
    <div>
      <p>{t(group.key, { n: group.renders.length })}</p>
      <ul>
        {#each group.renders.slice(0, MAX_NAMES) as render, index (index)}
          <li>{render.name}<br /><small>{render.folder}</small></li>
        {/each}
      </ul>
      {#if group.renders.length > MAX_NAMES}
        <p class="muted">{t('originals.more', { n: group.renders.length - MAX_NAMES })}</p>
      {/if}
    </div>
  {/each}
  {#if renders}<p class="muted">{t('renders.intro')}</p>{/if}
</div>

<style>
  .exports {
    display: grid;
    gap: 14px;
    justify-items: start;
  }
  .exports > * {
    max-width: 100%;
  }
  .exports > p {
    max-width: 70ch;
  }
  .size {
    text-align: right;
    white-space: nowrap;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    padding: 4px 0;
    overflow-wrap: anywhere;
  }
</style>
