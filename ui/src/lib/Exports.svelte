<!--
  The exports of a project: what the team has, with the timeline, the author
  and the date. The window also passes `renders`: the renders of this
  workstation that the team does not have, and `refile`: what puts the files of
  a folder like `Export` where the exports go.
-->
<script lang="ts">
  import { untrack, type Snippet } from 'svelte';

  import { renderGroups, type RenderList } from './agent';
  import { exportsOf, HISTORY_PAGE, type FileSummary } from './api';
  import type { FileSource } from './Files.svelte';
  import { EXPORT_SEARCH, exportName, FOLDERS, misplacedExport, type Layout } from './folders';
  import { errorMessage, reasonText } from './format';
  import { t } from './i18n';
  import { fileSize } from './manifest';
  import { whenText } from './when';

  /** Names shown for each group. */
  const MAX_NAMES = 10;
  /** Pages read at once while they hold no export: other files have the word. */
  const MAX_PAGES = 8;

  let {
    files,
    layout,
    renders = null,
    refile = null,
    now,
    shown = true,
    action,
  }: {
    files: FileSource['files'];
    layout: Layout;
    renders?: (() => Promise<RenderList>) | null;
    refile?: (() => Promise<unknown>) | null;
    now: number;
    /** Read again each time it comes back on the screen. */
    shown?: boolean;
    /** What the web admin does with an export. */
    action?: Snippet<[FileSummary]>;
  } = $props();

  let exports = $state<FileSummary[]>([]);
  let misplaced = $state<FileSummary[]>([]);
  let moving = $state(false);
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
      const found: FileSummary[] = [];
      const elsewhere: FileSummary[] = [];
      let from = before;
      for (let read = 0; read < MAX_PAGES && found.length === 0; read += 1) {
        const page = await files(EXPORT_SEARCH, false, from);
        found.push(...exportsOf(page, layout));
        elsewhere.push(...page.filter((file) => misplacedExport(layout, file.path) !== null));
        from = page.length === HISTORY_PAGE ? (page.at(-1)?.change ?? null) : null;
        if (from === null) {
          break;
        }
      }
      exports = [...(before === null ? [] : exports), ...found];
      misplaced = [...(before === null ? [] : misplaced), ...elsewhere];
      next = from;
    } catch (e) {
      error = errorMessage(e);
    }
    working = false;
  }

  async function move() {
    if (!refile) {
      return;
    }
    moving = true;
    let failure = '';
    try {
      await refile();
    } catch (e) {
      failure = errorMessage(e);
    }
    await list(null);
    error ||= failure;
    moving = false;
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
  {#if misplaced.length > 0}
    {const values = $derived({ n: misplaced.length, folder: FOLDERS[layout].exports })}
    <div class="misplaced">
      <p class="warn">{t('exports.misplaced', values)}</p>
      <ul>
        {#each misplaced.slice(0, MAX_NAMES) as file (file.path)}<li>{file.path}</li>{/each}
      </ul>
      {#if misplaced.length > MAX_NAMES}
        <p class="muted">{t('originals.more', { n: misplaced.length - MAX_NAMES })}</p>
      {/if}
      {#if refile}
        <button onclick={move} disabled={working || moving} aria-busy={moving}>
          {t(moving ? 'exports.moving' : 'exports.move', values)}
        </button>
      {:else}
        <p class="muted">{t('exports.move_where', values)}</p>
      {/if}
    </div>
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
          {const when = $derived(whenText(file.published_at, now))}
          <tr>
            <td>
              <strong>{exportName(file.path)}</strong>
              {#if file.timeline}
                <br /><small>{t('renders.timeline', { timeline: file.timeline })}</small>
              {/if}
              {#if file.on_proxies}
                <br /><small class="warn">{t('renders.on_proxies', { n: file.on_proxies })}</small>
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
      <p>{t(group.key, { n: group.renders.length, folder: FOLDERS[layout].exports })}</p>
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
  {#if renders}<p class="muted">{t('renders.intro', { folder: FOLDERS[layout].exports })}</p>{/if}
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
  .misplaced {
    display: grid;
    gap: 8px;
    justify-items: start;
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
