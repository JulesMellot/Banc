<!-- One project: where it stands, what an admin can do, and its files. -->
<script lang="ts">
  import Row from '../app/Row.svelte';
  import { behindText } from '../lib/agent';
  import { api, type FileSummary } from '../lib/api';
  import Exports from '../lib/Exports.svelte';
  import Files, { type FileSource } from '../lib/Files.svelte';
  import { copiesOf } from '../lib/home';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import { behindOf } from '../lib/overview';
  import { hrefOf } from '../lib/routes';
  import { nextTab } from '../lib/tabs';
  import { dayText } from '../lib/when';
  import Archiving from './Archiving.svelte';
  import Head from './Head.svelte';
  import Links from './Links.svelte';
  import type { Team } from './team.svelte';

  let { team, id }: { team: Team; id: number } = $props();

  const TABS = ['files', 'exports', 'links'] as const;
  let tab = $state<(typeof TABS)[number]>('files');
  /** The export someone wants to show. */
  let sharing = $state<string | null>(null);
  let renaming = $state(false);
  let name = $state('');
  let busy = $state(false);
  let tabs = $state<HTMLElement>();

  const project = $derived(team.projects.find((one) => one.id === id));
  const title = $derived(project?.title ?? project?.name ?? '');
  const archived = $derived(project?.archived_at != null);
  const late = $derived(
    archived || project?.layout !== 'numbered' ? null : behindText(behindOf(team.machines), 'this'),
  );
  const copies = $derived(copiesOf(team.safety?.projects.find((one) => one.id === id)));

  const source: FileSource = {
    files: (search, retired, before) => api.projectFiles(id, search, retired, before),
    history: (path, before) => api.fileHistory(id, path, before),
  };

  async function act(action: () => Promise<void>) {
    busy = true;
    const done = await team.change(action);
    busy = false;
    return done;
  }

  async function rename(event: SubmitEvent) {
    event.preventDefault();
    if (await act(() => api.renameProject(id, name.trim()))) {
      renaming = false;
    }
  }

  async function forget() {
    if (
      await team.asking.ask(
        t('projects.forget'),
        t('projects.forget_confirm', { name: title }),
        'projects.forget_yes',
        true,
      )
    ) {
      await act(() => api.forgetResolveProject(id));
    }
  }

  async function reopen() {
    if (
      await team.asking.ask(
        t('archive.reopen_title', { name: title }),
        t('archive.reopen_confirm'),
        'archive.reopen',
      )
    ) {
      await act(() => api.reopenProject(id));
    }
  }

  /** The window holds the admin key, and nothing is deleted without it. */
  function erase() {
    window.location.href = 'banc://erase';
  }

  function move(event: KeyboardEvent) {
    const next = nextTab(event.key, TABS.indexOf(tab), TABS.length);
    if (next !== null) {
      event.preventDefault();
      tab = TABS[next]!;
      tabs?.querySelectorAll<HTMLElement>('[role=tab]')[next]?.focus();
    }
  }
</script>

{#snippet share(file: FileSummary)}
  <button class="link" onclick={() => ((sharing = file.path), (tab = 'links'))}>
    {t('links.share')}
  </button>
{/snippet}

{#if !project}
  <Head title={t('common.gone')} back={{ page: 'projects', text: t('nav.projects') }} />
  <p>{t('error.project_unknown')}</p>
{:else}
  <Head
    {title}
    intro={t('projects.summary', {
      n: project.files,
      size: fileSize(project.bytes),
      day: dayText(project.created_at, team.now),
    })}
    back={archived
      ? { page: 'archives', text: t('window.archives') }
      : { page: 'projects', text: t('nav.projects') }}
  />

  {#if project.erased}
    <div class="note">
      <div>
        <strong>{t('projects.erased')}</strong>
        <p>
          {project.erasing?.length
            ? t('projects.erasing', { depots: project.erasing.join(', ') })
            : t('projects.erased_hint')}
        </p>
      </div>
    </div>
  {:else if archived}
    <div class="note">
      <div>
        <strong>
          {t('projects.archived_on', { day: dayText(project.archived_at ?? null, team.now) })}
        </strong>
        <p>{t('projects.archived_help')}</p>
      </div>
      <button onclick={reopen} disabled={busy}>{t('archive.reopen')}</button>
    </div>
  {/if}

  <div class="rows">
    {#if !project.erased}
      <Row title={t('safety.copies')}>
        {#if copies}
          <span class={copies.tone}>{t(copies.text.key, copies.text.values)}</span>
        {:else if !archived}
          <span class="muted">
            {t(team.safety === undefined ? 'copies.counting' : 'copies.unknown')}
          </span>
        {/if}
        <small>{t('projects.at_nas', { n: project.at_depot, total: project.files })}</small>
        {#snippet action()}
          {#if copies && ['bad', 'warn'].includes(copies.tone)}
            <a href={hrefOf({ page: 'files' })}>{t('projects.see_files')}</a>
          {/if}
        {/snippet}
      </Row>
    {/if}
    <Row title={t('projects.column.resolve')}>
      <span class={{ muted: !project.resolve }}>
        {project.resolve ?? t('projects.never_opened')}
      </span>
      {#snippet action()}
        {#if project.resolve}
          <button class="link" onclick={forget} disabled={busy}>{t('projects.forget')}</button>
        {/if}
      {/snippet}
    </Row>
    <Row title={t('projects.name')}>
      {title}
      {#if project.title}<small>{t('projects.first_name', { name: project.name })}</small>{/if}
      {#snippet action()}
        {#if !renaming}
          <button class="link" onclick={() => ((name = title), (renaming = true))}>
            {t('projects.rename')}
          </button>
        {/if}
      {/snippet}
      {#snippet more()}
        {#if renaming}
          <form onsubmit={rename}>
            <label>
              {t('projects.new_name')}
              <input bind:value={name} required maxlength="64" autocomplete="off" />
              <small>{t('projects.rename_help')}</small>
            </label>
            <div class="actions">
              <button type="submit" disabled={busy || name.trim() === ''}>
                {t('projects.rename')}
              </button>
              <button type="button" class="link" onclick={() => (renaming = false)}>
                {t('common.cancel')}
              </button>
            </div>
          </form>
        {/if}
      {/snippet}
    </Row>
    {#if !archived}
      <Archiving {team} {project} />
    {:else if !project.erased}
      <Row title={t('projects.content')}>
        <span class="muted">{t('projects.erase_help')}</span>
        {#snippet action()}
          <button class="link" onclick={erase}>{t('projects.erase')}</button>
        {/snippet}
      </Row>
    {/if}
  </div>

  {#if late}<p class="warn wide">{t(late.key, late.values)}</p>{/if}

  {#if !project.erased}
    <div
      class="tabs"
      role="tablist"
      tabindex="-1"
      aria-label={t('projects.tabs')}
      bind:this={tabs}
      onkeydown={move}
    >
      {#each TABS as one (one)}
        <button
          role="tab"
          id="tab-{one}"
          aria-controls="panel"
          aria-selected={tab === one}
          tabindex={tab === one ? 0 : -1}
          onclick={() => (tab = one)}
        >
          {t(`projects.tab.${one}`)}
        </button>
      {/each}
    </div>
    <div role="tabpanel" id="panel" aria-labelledby="tab-{tab}">
      {#if tab === 'files'}
        <Files {source} now={team.now} />
      {:else if tab === 'exports'}
        <Exports
          files={source.files}
          layout={project.layout ?? 'classic'}
          now={team.now}
          action={archived ? undefined : share}
        />
      {:else}
        <Links {team} project={id} bind:sharing />
      {/if}
    </div>
  {/if}
{/if}

<style>
  .rows {
    margin-top: 8px;
  }
  .tabs {
    display: flex;
    gap: 22px;
    margin: 32px 0 16px;
    border-bottom: 1px solid var(--line);
  }
  .tabs button {
    margin-bottom: -1px;
    padding: 6px 0 9px;
    color: var(--muted);
    background: none;
    border: 0;
    border-bottom: 2px solid transparent;
    border-radius: 0;
  }
  .tabs button:hover,
  .tabs button[aria-selected='true'] {
    color: var(--fg);
    background: none;
  }
  .tabs button[aria-selected='true'] {
    border-bottom-color: var(--fg);
  }
</style>
