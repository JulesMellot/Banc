<!-- All that concerns this workstation, one line each. -->
<script lang="ts">
  import { isLow, isOld, type AgentStatus, type Commands } from '../lib/agent';
  import type { Project } from '../lib/api';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import type { Screen } from './Nav.svelte';
  import type { Projects } from './projects.svelte';
  import Row from './Row.svelte';
  import type { Library, Settings } from './station.svelte';
  import StationAbout from './StationAbout.svelte';
  import StationBanc from './StationBanc.svelte';
  import StationLeave from './StationLeave.svelte';
  import StationLibrary from './StationLibrary.svelte';
  import StationPackages from './StationPackages.svelte';
  import StationResolve from './StationResolve.svelte';
  import StationSettings from './StationSettings.svelte';

  let {
    banc,
    status,
    appVersion,
    projects,
    settings,
    library,
    works,
    signs,
    onChanged,
    onFree,
    onGo,
  }: {
    banc: Commands;
    status: AgentStatus;
    appVersion: string;
    projects: Projects;
    settings: Settings;
    library: Library;
    works: boolean;
    signs: boolean;
    onChanged: (next: AgentStatus) => void;
    onFree: (project: Project) => void;
    onGo: (screen: Screen) => void;
  } = $props();

  let choosing = $state(false);
  let about = $state(false);
  const space = $derived(projects.space);
  const here = $derived(
    (projects.list ?? []).filter((project) => !project.erased && projects.isHere(project)),
  );
  const volume = $derived(status.volume?.state ?? 'unknown');
</script>

<h1>{t('window.station')}</h1>
<div class="rows">
  {#if works}<StationResolve {banc} {status} {onChanged} />{/if}
  {#if status.packages}<StationPackages {banc} packages={status.packages} {onChanged} />{/if}
  {#if works}
    <Row title={t('workstation.disk')}>
      {#if volume === 'missing'}
        <p class="bad">{t('workstation.disk_missing')}</p>
      {:else if space}
        <p class:warn={isLow(space)}>
          {t('workstation.disk_free', {
            free: fileSize(space.available),
            total: fileSize(space.total),
          })}
        </p>
      {:else}
        <p class="muted">{t('workstation.disk_none')}</p>
      {/if}
      {#snippet action()}
        {#if here.length > 0 && volume === 'ready'}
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
  <StationBanc {banc} {status} {appVersion} {onChanged} />
  {#if works}
    <StationSettings {settings} />
    <StationLibrary {banc} {library} />
    {#if (projects.list ?? []).length > 0}<StationLeave {banc} {projects} />{/if}
  {/if}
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
  .rows {
    margin-top: 12px;
  }
  li {
    padding: 3px 0;
  }
</style>
