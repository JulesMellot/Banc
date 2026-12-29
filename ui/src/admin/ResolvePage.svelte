<!-- The version of Resolve that the team must have, and who has it. -->
<script lang="ts">
  import type { PackageBuild } from '../lib/api';
  import { t } from '../lib/i18n';
  import { hrefOf } from '../lib/routes';
  import { stations, usesResolve } from '../lib/software';
  import { Editing } from './editing.svelte';
  import Head from './Head.svelte';
  import ResolveInstallers from './ResolveInstallers.svelte';
  import SaveBar from './SaveBar.svelte';
  import Stations from './Stations.svelte';
  import type { Team } from './team.svelte';
  import type { Uploads } from './uploads.svelte';

  let { team, uploads }: { team: Team; uploads: Uploads } = $props();

  // svelte-ignore state_referenced_locally
  const editing = new Editing(team, () => {
    const asked = team.manifest?.draft.resolve;
    return {
      version: asked?.version ?? '',
      installers: structuredClone($state.snapshot(asked?.builds ?? [])) as PackageBuild[],
      allowDowngrade: asked?.allow_downgrade ?? false,
    };
  });

  async function save(event: SubmitEvent) {
    event.preventDefault();
    const { version, installers, allowDowngrade } = $state.snapshot(editing.value);
    const resolve = version.trim()
      ? { version: version.trim(), builds: installers, allow_downgrade: allowDowngrade }
      : null;
    await editing.save(() => team.saveDraft((draft) => ({ ...draft, resolve })));
  }
</script>

<Head
  title={t('software.resolve')}
  intro={t('packages.resolve_intro')}
  back={{ page: 'software', text: t('nav.software') }}
/>
<form class="page" onsubmit={save}>
  <label class="version">
    {t('packages.resolve_version')}
    <input
      bind:value={editing.value.version}
      oninput={editing.touch}
      required={editing.value.installers.length > 0}
      pattern={'[0-9]+([.][0-9]+){1,2}'}
      autocomplete="off"
      spellcheck="false"
    />
    <small>{t('packages.resolve_hint')}</small>
  </label>
  <p class="wide">
    {t('packages.resolve_plan')}
    <a href={hrefOf({ page: 'switchover' })}>{t('switchover.plan')}</a>
  </p>
  <ResolveInstallers
    files={team.files}
    {uploads}
    installers={editing.value.installers}
    allowDowngrade={editing.value.allowDowngrade}
    onInstallers={(next) => ((editing.value.installers = next), editing.touch())}
    onDowngrade={(allow) => ((editing.value.allowDowngrade = allow), editing.touch())}
  />
  <SaveBar {editing} disabled={uploads.sending !== null} />
</form>

<Stations machines={stations(team.machines).filter(usesResolve)}>
  {#snippet state(machine)}
    {const report = $derived(team.grid.find((one) => one.machine_id === machine.id)?.report)}
    {#if machine.resolve}
      <span class={report?.resolve_mismatch ? 'bad' : ''}>{machine.resolve.version}</span>
    {:else}
      <span class={report?.resolve_mismatch ? 'bad' : 'muted'}>
        {t('machines.resolve_missing')}
      </span>
    {/if}
    {#if report?.resolve_mismatch}
      <br /><small>{t('machine.blocked', { version: report.resolve_required ?? '' })}</small>
    {/if}
    {#if report?.resolve_installer}
      <br /><small>{t(`grid.resolve.${report.resolve_installer.phase}`)}</small>
    {/if}
  {/snippet}
</Stations>

<style>
  .version {
    max-width: 320px;
  }
</style>
