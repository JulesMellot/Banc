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
  import { HISTORY_PAGE } from './api';
  import { errorMessage, relativeTime } from './format';
  import { t } from './i18n';
  import { fileSize } from './manifest';

  let {
    source,
    actions = null,
    now,
    disabled = false,
  }: {
    source: FileSource;
    actions?: FileActions | null;
    now: number;
    disabled?: boolean;
  } = $props();

  let shown = $state(false);
  let search = $state('');
  let retired = $state(false);
  let files = $state<FileSummary[]>([]);
  let moreFiles = $state(false);
  let open = $state<FileSummary | null>(null);
  let revisions = $state<FileRevision[]>([]);
  let moreRevisions = $state(false);
  let working = $state<'list' | 'restore' | 'retire' | null>(null);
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
  }

  function reload() {
    open = null;
    done = '';
    void work('list', () => list());
  }

  function toggle() {
    shown = !shown;
    if (shown) {
      reload();
    }
  }

  function find(event: SubmitEvent) {
    event.preventDefault();
    reload();
  }

  function choose(file: FileSummary) {
    done = '';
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
    if (away && !window.confirm(t('history.retire_confirm', { path: file.path }))) {
      return;
    }
    done = '';
    void work('retire', async () => {
      await actions!.retire!(file.path, file.revision, away);
      done = t(away ? 'history.retired' : 'history.returned', { path: file.path });
      open = null;
      await list();
    });
  }

  function by(user: string, machine: string, at: number): string {
    const when = relativeTime(at, now);
    return user ? t('history.by', { user, machine, when }) : t('history.by_unknown', { when });
  }
</script>

<button class="ghost" onclick={toggle} aria-expanded={shown} disabled={working !== null}>
  {t('history.title')}
</button>
{#if shown}
  <div>
    <form onsubmit={find}>
      <label>
        {t('history.search')}
        <input bind:value={search} maxlength="120" autocomplete="off" />
      </label>
      <label>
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
      <button type="submit" disabled={working !== null}>{t('history.find')}</button>
    </form>
    {#if working}<p aria-live="polite">{t(`history.working.${working}`)}</p>{/if}
    {#if error}<p role="alert">{error}</p>{/if}
    {#if done}<p role="status">{done}</p>{/if}
    {#if files.length === 0 && working === null && !error}
      <p>{t(retired ? 'history.none_retired' : 'history.none')}</p>
    {/if}
    <ul>
      {#each files as file (file.path)}
        <li>
          <button
            class="ghost small"
            onclick={() => choose(file)}
            aria-expanded={open?.path === file.path}
            disabled={working !== null}
          >
            {file.path}
          </button>
          <small>
            {t('history.revision', { revision: file.revision })}, {fileSize(file.size)}.
            {by(file.user, file.machine, file.published_at)}
            {#if file.retired_at !== null}
              {t('history.retired_when', { when: relativeTime(file.retired_at, now) })}
            {/if}
          </small>
          {#if open?.path === file.path}
            {#if actions?.retire}
              <p>
                <button
                  class="ghost small"
                  onclick={() => retire(file, file.retired_at === null)}
                  disabled={busy}
                >
                  {t(file.retired_at === null ? 'history.retire' : 'history.return')}
                </button>
              </p>
            {/if}
            <ul>
              {#each revisions as one (one.revision)}
                <li>
                  <strong>{t('history.revision', { revision: one.revision })}</strong>
                  <small>
                    {fileSize(one.size)}. {by(one.user, one.machine, one.published_at)}
                    {#if one.restored_from !== null}
                      {t('history.restored_from', { revision: one.restored_from })}
                    {/if}
                    {#if one.copies === 0}
                      {t('history.no_copy')}
                    {:else if !one.at_depot}
                      {t('history.not_at_depot')}
                    {/if}
                  </small>
                  {#if one.revision === file.revision}
                    <small>{t('history.current')}</small>
                  {:else if actions && one.copies > 0}
                    <button
                      class="ghost small"
                      onclick={() => restore(file, one.revision)}
                      disabled={busy}
                    >
                      {t('history.restore')}
                    </button>
                  {/if}
                </li>
              {/each}
            </ul>
            {#if moreRevisions}
              <button
                class="ghost small"
                onclick={() => work('list', () => look(file, revisions.at(-1)?.revision ?? null))}
                disabled={working !== null}
              >
                {t('history.older')}
              </button>
            {/if}
          {/if}
        </li>
      {/each}
    </ul>
    {#if moreFiles}
      <button
        class="ghost"
        onclick={() => work('list', () => list(files.at(-1)?.change ?? null))}
        disabled={working !== null}
      >
        {t('history.more')}
      </button>
    {/if}
  </div>
{/if}

<style>
  ul {
    list-style: none;
    padding: 0;
  }
  ul ul {
    padding-left: 1rem;
  }
  li {
    padding: 0.4rem 0;
    overflow-wrap: anywhere;
  }
  p {
    margin: 0.4rem 0;
    overflow-wrap: anywhere;
  }
</style>
