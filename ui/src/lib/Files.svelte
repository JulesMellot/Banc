<!--
  The files of a project and their revisions. The web admin only looks. The
  window also passes `actions`.
-->
<script lang="ts" module>
  import type { FileRevision, FileSummary } from './api';

  export interface FileSource {
    files: (search: string, retired: boolean, before: number | null) => Promise<FileSummary[]>;
    history: (path: string, before: number | null) => Promise<FileRevision[]>;
  }

  export interface FileActions {
    /** Where the content went. */
    restore: (path: string, revision: number, base: number) => Promise<{ path: string }>;
    /** Null for who may not retire a file. */
    retire: ((path: string, revision: number, retired: boolean) => Promise<void>) | null;
  }
</script>

<script lang="ts">
  import { untrack } from 'svelte';

  import { HISTORY_PAGE } from './api';
  import { errorMessage } from './format';
  import { t } from './i18n';
  import { fileSize } from './manifest';
  import { whenText } from './when';

  let {
    source,
    actions = null,
    now,
    disabled = false,
    shown = true,
  }: {
    source: FileSource;
    actions?: FileActions | null;
    now: number;
    disabled?: boolean;
    /** Read again each time it comes back on the screen. */
    shown?: boolean;
  } = $props();

  let search = $state('');
  let retired = $state(false);
  let files = $state<FileSummary[]>([]);
  let moreFiles = $state(false);
  let open = $state<FileSummary | null>(null);
  let revisions = $state<FileRevision[]>([]);
  let moreRevisions = $state(false);
  let working = $state<'list' | 'restore' | 'retire' | null>(null);
  /** The file the person is about to take out of the project. */
  let leaving = $state<string | null>(null);
  let error = $state('');
  let done = $state('');
  const busy = $derived(disabled || working !== null);

  async function work(what: 'list' | 'restore' | 'retire', does: () => Promise<void>) {
    working = what;
    error = '';
    try {
      await does();
    } catch (e) {
      error = errorMessage(e);
    }
    working = null;
  }

  async function list(before: number | null = null) {
    const page = await source.files(search.trim(), retired, before);
    files = before === null ? page : [...files, ...page];
    moreFiles = page.length === HISTORY_PAGE;
  }

  async function look(file: FileSummary, before: number | null = null) {
    const page = await source.history(file.path, before);
    revisions = before === null ? page : [...revisions, ...page];
    moreRevisions = page.length === HISTORY_PAGE;
    open = file;
    leaving = null;
  }

  function reload() {
    open = null;
    leaving = null;
    done = '';
    void work('list', () => list());
  }

  $effect(() => {
    if (shown) {
      untrack(() => {
        // Not under someone who reads the history of a file.
        if (open === null && working === null) {
          reload();
        }
      });
    }
  });

  function find(event: SubmitEvent) {
    event.preventDefault();
    reload();
  }

  function choose(file: FileSummary) {
    done = '';
    leaving = null;
    if (open?.path === file.path) {
      open = null;
    } else {
      void work('list', () => look(file));
    }
  }

  function restore(file: FileSummary, revision: number) {
    done = '';
    void work('restore', async () => {
      const kept = await actions!.restore(file.path, revision, file.revision);
      done =
        kept.path === file.path
          ? t('history.restored', { path: file.path, revision })
          : t('history.restored_beside', { path: file.path, kept: kept.path });
      open = null;
      await list();
    });
  }

  function retire(file: FileSummary, away: boolean) {
    done = '';
    leaving = null;
    void work('retire', async () => {
      await actions!.retire!(file.path, file.revision, away);
      done = t(away ? 'history.retired' : 'history.returned', { path: file.path });
      open = null;
      await list();
    });
  }

  function by(user: string, at: number): string {
    const when = whenText(at, now);
    return user ? t('history.by', { user, when }) : t('history.by_unknown', { when });
  }

  const from = (machine: string) => (machine ? t('history.by_title', { machine }) : undefined);
</script>

{#snippet revision(file: FileSummary, one: FileRevision)}
  <tr>
    <td><strong>{t('history.revision', { revision: one.revision })}</strong></td>
    <td class="muted">
      <span title={from(one.machine)}>{by(one.user, one.published_at)}</span>
      {#if one.restored_from !== null}
        <br />{t('history.restored_from', { revision: one.restored_from })}
      {/if}
      {#if one.copies === 0}
        <br /><span class="warn">{t('history.no_copy')}</span>
      {:else if !one.at_depot}
        <br /><span class="warn">{t('history.not_at_depot')}</span>
      {/if}
    </td>
    <td class="end muted">{fileSize(one.size)}</td>
    <td class="end">
      {#if one.revision === file.revision}
        <span class="muted">{t('history.current')}</span>
      {:else if actions && one.copies > 0}
        <button class="link" onclick={() => restore(file, one.revision)} disabled={busy}>
          {t('history.restore')}
        </button>
      {/if}
    </td>
  </tr>
{/snippet}

<div class="files">
  <form onsubmit={find}>
    <label>
      <span class="sr">{t('history.search')}</span>
      <input
        bind:value={search}
        maxlength="120"
        autocomplete="off"
        placeholder={t('history.search')}
      />
    </label>
    <button type="submit" disabled={working !== null}>{t('history.find')}</button>
    <label class="check">
      <input
        type="checkbox"
        checked={retired}
        onchange={(event) => {
          retired = event.currentTarget.checked;
          reload();
        }}
        disabled={working !== null}
      />
      {t('history.show_retired')}
    </label>
  </form>
  <div aria-live="polite">
    {#if working && (working !== 'list' || files.length === 0)}
      <p class="muted">{t(`history.working.${working}`)}</p>
    {/if}
    {#if error}<p role="alert">{error}</p>{/if}
    {#if done}<p>{done}</p>{/if}
    {#if files.length === 0 && working === null && !error}
      <p class="muted">{t(retired ? 'history.none_retired' : 'history.none')}</p>
    {/if}
  </div>
  <ul>
    {#each files as file (file.path)}
      <li>
        <div class="row">
          <button
            class="link"
            onclick={() => choose(file)}
            aria-expanded={open?.path === file.path}
            disabled={working !== null}
          >
            {file.path}
          </button>
          <small title={from(file.machine)}>
            {file.retired_at === null
              ? by(file.user, file.published_at)
              : t('history.retired_when', { when: whenText(file.retired_at, now) })}
          </small>
          <small class="end">{fileSize(file.size)}</small>
        </div>
        {#if open?.path === file.path}
          <div class="history">
            <table>
              <tbody>
                {#each revisions as one (one.revision)}{@render revision(file, one)}{/each}
              </tbody>
            </table>
            {#if moreRevisions}
              <button
                class="link"
                onclick={() => work('list', () => look(file, revisions.at(-1)?.revision ?? null))}
                disabled={working !== null}
              >
                {t('history.older')}
              </button>
            {/if}
            {#if actions?.retire}
              {#if file.retired_at !== null}
                <button class="link" onclick={() => retire(file, false)} disabled={busy}>
                  {t('history.return')}
                </button>
              {:else if leaving === file.path}
                <p>{t('history.retire_confirm', { path: file.path })}</p>
                <div class="choice">
                  <button class="danger" onclick={() => retire(file, true)} disabled={busy}>
                    {t('history.retire_yes')}
                  </button>
                  <button class="link" onclick={() => (leaving = null)}>
                    {t('history.retire_no')}
                  </button>
                </div>
              {:else}
                <button class="link" onclick={() => (leaving = file.path)} disabled={busy}>
                  {t('history.retire')}
                </button>
              {/if}
            {/if}
          </div>
        {/if}
      </li>
    {/each}
  </ul>
  {#if moreFiles}
    <button
      class="link"
      onclick={() => work('list', () => list(files.at(-1)?.change ?? null))}
      disabled={working !== null}
    >
      {t('history.more')}
    </button>
  {/if}
</div>

<style>
  .files {
    display: grid;
    gap: 12px;
    justify-items: start;
  }
  .files > * {
    max-width: 100%;
  }
  form {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
    max-width: none;
  }
  form label:first-child {
    width: 240px;
  }
  label.check {
    align-items: center;
  }
  ul {
    width: 100%;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    border-bottom: 1px solid var(--line);
  }
  .row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(90px, max-content) 76px;
    gap: 12px;
    align-items: center;
    padding: 7px 0;
  }
  .row .link {
    justify-content: flex-start;
    font-weight: 400;
    overflow-wrap: anywhere;
    text-decoration-color: transparent;
  }
  .row .link:hover:not(:disabled),
  .row .link[aria-expanded='true'] {
    text-decoration-color: currentColor;
  }
  .end {
    text-align: right;
    white-space: nowrap;
  }
  .history {
    display: grid;
    gap: 10px;
    justify-items: start;
    padding: 0 0 14px 18px;
  }
  .choice {
    display: flex;
    align-items: center;
    gap: 14px;
  }
</style>
