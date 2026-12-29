<!-- All that concerns this workstation, one line each. -->
<script lang="ts">
  import Language from '../lib/Language.svelte';
  import { isLow, isOld, type AgentStatus, type Commands } from '../lib/agent';
  import type { Project } from '../lib/api';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import { todo, type Setup } from '../lib/todo';
  import { ring, rings, setRings } from './bell';
  import DiskChoice from './DiskChoice.svelte';
  import type { Screen } from './Nav.svelte';
  import type { Projects } from './projects.svelte';
  import Row from './Row.svelte';
  import type { Library, Settings } from './setup.svelte';
  import StationAbout from './StationAbout.svelte';
  import StationBanc from './StationBanc.svelte';
  import StationLeave from './StationLeave.svelte';
  import StationLibrary from './StationLibrary.svelte';
  import StationPackages from './StationPackages.svelte';
  import StationResolve from './StationResolve.svelte';
  import StationSettings from './StationSettings.svelte';

  let {
    banc,
    setup,
    settled,
    appVersion,
    projects,
    settings,
    library,
    works,
    camera,
    signs,
    onChanged,
    onFree,
    onFreeCards,
    onGo,
    onReplay,
  }: {
    banc: Commands;
    setup: Setup;
    /** Nothing is left, neither for the person nor for Banc. */
    settled: boolean;
    appVersion: string;
    projects: Projects;
    settings: Settings;
    library: Library;
    works: boolean;
    /** A camera assistant: nothing of Resolve is asked for. */
    camera: boolean;
    signs: boolean;
    onChanged: (next: AgentStatus) => void;
    onFree: (project: Project) => void;
    /** The cards of the shoot, all in one place. */
    onFreeCards: () => void;
    onGo: (screen: Screen) => void;
    onReplay: () => void;
  } = $props();

  const status = $derived(setup.status);
  const left = $derived(todo(setup));
  let choosing = $state(false);
  let about = $state(false);
  const space = $derived(projects.space);
  const here = $derived(
    (projects.list ?? []).filter((project) => !project.erased && projects.isHere(project)),
  );
  const edits = $derived(works && !camera);
  let sounds = $state(rings());
  const volume = $derived(status.volume?.state ?? 'unknown');

  function toggleSound() {
    sounds = !sounds;
    setRings(sounds);
    // Heard at once: how loud it is depends on the computer.
    ring();
  }
</script>

<h1>{t('window.station')}</h1>

{#snippet resolveRow()}<StationResolve {banc} {status} {onChanged} />{/snippet}
{#snippet packagesRow()}
  {#if status.packages}<StationPackages {banc} packages={status.packages} {onChanged} />{/if}
{/snippet}
{#snippet settingsRow()}<StationSettings {settings} />{/snippet}
{#snippet libraryRow()}<StationLibrary {banc} {library} />{/snippet}
{#snippet diskToChoose()}
  <Row title={t('workstation.disk')}>
    <p class="warn">{t('todo.disk')}</p>
    {#snippet more()}
      {#if projects.disks}
        <DiskChoice {banc} list={projects.disks} onReady={projects.onSettled} />
      {/if}
    {/snippet}
  </Row>
{/snippet}

{#if left.length > 0}
  <section class="todo">
    <h2>{t('todo.title')}</h2>
    <div class="rows">
      {#if left.includes('disk')}{@render diskToChoose()}{/if}
      {#if left.includes('resolve')}{@render resolveRow()}{/if}
      {#if left.includes('packages')}{@render packagesRow()}{/if}
      {#if left.includes('settings')}{@render settingsRow()}{/if}
      {#if left.includes('library')}{@render libraryRow()}{/if}
    </div>
  </section>
{:else if setup.fresh}
  <p class={['fresh', { ok: settled }]} role="status">
    {t(settled ? 'todo.ready' : 'todo.wait')}
  </p>
{/if}
<div class="rows">
  {#if edits && !left.includes('resolve')}{@render resolveRow()}{/if}
  {#if !left.includes('packages')}{@render packagesRow()}{/if}
  {#if works && !left.includes('disk')}
    <Row title={t('workstation.disk')}>
      {#if volume === 'missing'}
        <p class="bad">{t('workstation.disk_missing')}</p>
      {:else if space}
        <p class={{ warn: isLow(space) }}>
          {t('workstation.disk_free', {
            free: fileSize(space.available),
            total: fileSize(space.total),
          })}
        </p>
      {:else}
        <p class="muted">{t('workstation.disk_none')}</p>
      {/if}
      {#snippet action()}
        {#if camera && volume === 'ready'}
          <button class="link" onclick={onFreeCards}>{t('workstation.free')}</button>
        {:else if here.length > 0 && volume === 'ready'}
          <button class="link" onclick={() => (choosing = !choosing)} aria-expanded={choosing}>
            {t('workstation.free')}
          </button>
        {/if}
      {/snippet}
      {#snippet more()}
        {#if choosing}
          <p class="muted">{t('workstation.free_where')}</p>
          <ul class="plain">
            {#each here as project (project.id)}
              <li>
                <button class="link" onclick={() => onFree(project)}>
                  {project.title ?? project.name}
                </button>
                {#if isOld(space, project.name, projects.now)}
                  <small>{t('workstation.free_old')}</small>
                {/if}
              </li>
            {/each}
          </ul>
        {/if}
      {/snippet}
    </Row>
  {/if}
  {#if camera}
    <Row title={t('today.bell')}>
      <p>{t(sounds ? 'today.bell.on' : 'today.bell.off')}</p>
      {#snippet action()}
        <button class="link" onclick={toggleSound}>
          {t(sounds ? 'today.bell.mute' : 'today.bell.unmute')}
        </button>
      {/snippet}
    </Row>
  {/if}
  <StationBanc {banc} {status} {appVersion} {onChanged} />
  {#if works}
    {#if edits && !left.includes('settings')}{@render settingsRow()}{/if}
    {#if edits && !left.includes('library')}{@render libraryRow()}{/if}
    {#if (projects.list ?? []).length > 0}<StationLeave {banc} {projects} />{/if}
  {/if}
  <Row title={t('language.label')}><Language /></Row>
  <Row title={t('workstation.admin')}>
    <div class="actions">
      {#if signs}
        <button class="link" onclick={() => onGo({ name: 'sign' })}>
          {t('window.sign_action')}
        </button>
        <button class="link" onclick={() => onGo({ name: 'erase', wake: Date.now() })}>
          {t('erase.action')}
        </button>
      {/if}
      <button class="link" onclick={() => onGo({ name: 'key' })}>{t('adminkey.title')}</button>
    </div>
  </Row>
  {#if status.enrollment?.person_role === 'admin'}
    <Row title={t('replay.title')}>
      <p>{t('replay.text')}</p>
      {#snippet action()}
        <button class="link" onclick={onReplay}>{t('replay.action')}</button>
      {/snippet}
    </Row>
  {/if}
  <Row title={t('workstation.about')}>
    <p>{status.enrollment?.name}</p>
    {#snippet action()}
      <button class="link" onclick={() => (about = !about)} aria-expanded={about}>
        {t(about ? 'common.close' : 'window.see')}
      </button>
    {/snippet}
    {#snippet more()}
      {#if about}<StationAbout {status} />{/if}
    {/snippet}
  </Row>
</div>

<style>
  .todo {
    margin: 18px 0 30px;
  }
  .fresh {
    margin: 12px 0 0;
  }
  .rows {
    margin-top: 12px;
  }
  li {
    padding: 3px 0;
  }
</style>
