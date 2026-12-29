<!-- One software: its version, how it goes on each system, and who has it. -->
<script lang="ts">
  import { type Package, type PackageBuild } from '../lib/api';
  import { followVersion, packagesToFix } from '../lib/detect';
  import { t } from '../lib/i18n';
  import {
    blankBuild,
    blankPackage,
    foundKey,
    stateKey,
    SYSTEMS,
    tidyBuild,
  } from '../lib/manifest';
  import { hrefOf } from '../lib/routes';
  import { stationsOf, withoutPackage, withPackage } from '../lib/software';
  import BuildFields from './BuildFields.svelte';
  import { Editing } from './editing.svelte';
  import Head from './Head.svelte';
  import SaveBar from './SaveBar.svelte';
  import Sending from './Sending.svelte';
  import Stations from './Stations.svelte';
  import type { Team } from './team.svelte';
  import { toneOf } from './tone';
  import type { Uploads } from './uploads.svelte';

  let {
    team,
    uploads,
    id,
  }: {
    team: Team;
    uploads: Uploads;
    /** `null`: a software to add. */
    id: string | null;
  } = $props();

  const kept = $derived(team.manifest?.draft.packages.find((item) => item.id === id));

  function read(): Package | null {
    if (id === null) {
      return { ...blankPackage(), version: '' };
    }
    return kept ? structuredClone($state.snapshot(kept)) : null;
  }
  // svelte-ignore state_referenced_locally
  const editing = new Editing(team, read);
  const item = $derived(editing.value);

  const list = $derived(id === null ? [] : stationsOf(id, team.machines, team.grid));
  const wrong = $derived(item ? packagesToFix([item]).length > 0 : false);
  const taken = $derived(
    item !== null &&
      item.id !== id &&
      (team.manifest?.draft.packages.some((other) => other.id === item.id) ?? false),
  );

  function change(index: number, part: Partial<PackageBuild>) {
    const current = item?.builds[index];
    if (item && current) {
      item.builds[index] = tidyBuild({ ...current, ...part });
      editing.touch();
    }
  }

  async function sendFile(index: number, file: File) {
    const stored = await uploads.one(file);
    if (stored) {
      change(index, { file: { blake3: stored.blake3, size: stored.size, name: stored.name } });
    }
  }

  function addBuild() {
    if (item) {
      const os = SYSTEMS.find((one) => !item.builds.some((build) => build.os === one));
      item.builds.push(blankBuild(os));
      editing.touch();
    }
  }

  async function save(event: SubmitEvent) {
    event.preventDefault();
    const next = $state.snapshot(editing.value);
    if (!next || wrong || taken) {
      return;
    }
    const done = await editing.save(() =>
      team.saveDraft((draft) => withPackage(draft, next, id ?? next.id)),
    );
    if (done && next.id !== id) {
      window.location.replace(hrefOf({ page: 'package', id: next.id }));
    }
  }

  async function remove() {
    if (
      id !== null &&
      (await team.asking.ask(
        t('packages.remove_title', { name: id }),
        t('packages.remove_confirm'),
        'packages.remove',
        true,
      )) &&
      (await team.saveDraft((draft) => withoutPackage(draft, id)))
    ) {
      team.unsaved = false;
      window.location.hash = hrefOf({ page: 'software' });
    }
  }
</script>

{#if !item}
  <Head title={id ?? ''} back={{ page: 'software', text: t('nav.software') }} />
  <p>{t('packages.gone')}</p>
{:else}
  <Head
    title={id ?? t('packages.add')}
    intro={id === null ? t('packages.add_help') : undefined}
    back={{ page: 'software', text: t('nav.software') }}
  />
  <form class="page" onsubmit={save}>
    <div class="fields">
      <label>
        {t('packages.name')}
        <input
          bind:value={item.id}
          oninput={editing.touch}
          required
          pattern="[a-z0-9\-]+"
          maxlength="64"
          autocomplete="off"
          spellcheck="false"
        />
        <small>{t('packages.id_hint')}</small>
        {#if taken}<small class="bad">{t('packages.taken')}</small>{/if}
      </label>
      <label>
        {t('packages.version')}
        <input
          value={item.version}
          oninput={(event) => (followVersion(item, event.currentTarget.value), editing.touch())}
          required
          maxlength="64"
          autocomplete="off"
          placeholder={t('candidate.version_example')}
        />
      </label>
      <label class="check whole">
        <input type="checkbox" bind:checked={item.required} onchange={editing.touch} />
        <span>
          {t('packages.required')}<br />
          <small>{t('packages.required_help')}</small>
        </span>
      </label>
    </div>

    <div>
      <h2>{t('packages.builds')}</h2>
      {#each item.builds as build, index (index)}
        <BuildFields
          {build}
          version={item.version}
          files={team.files}
          sending={uploads.sending !== null}
          onChange={(part) => change(index, part)}
          onFile={(file) => sendFile(index, file)}
          onRemove={() => (item.builds.splice(index, 1), editing.touch())}
        />
      {:else}
        <p class="muted">{t('packages.no_builds')}</p>
      {/each}
      <Sending {uploads} />
      <p class="add">
        <button type="button" onclick={addBuild}>{t('packages.add_build')}</button>
      </p>
    </div>
    {#if wrong && editing.touched}<p role="alert">{t('detect.fix')}</p>{/if}
    <SaveBar {editing} disabled={wrong || taken || uploads.sending !== null} />
  </form>

  {#if id !== null}
    <Stations machines={list.map(({ machine }) => machine)}>
      {#snippet state(machine)}
        {const report = $derived(list.find((one) => one.machine.id === machine.id)?.item)}
        {const found = $derived(foundKey(report?.found))}
        {#if report}
          <span class={toneOf(report.state)}>{t(stateKey(report.state, report.found))}</span>
          {#if report.version && report.version !== item.version}
            <span class="muted">{report.version}</span>
          {/if}
          {#if found}<br /><small>{t(found)}</small>{/if}
          {#if report.error}<br /><small><code>{report.error}</code></small>{/if}
        {:else}
          <span class="muted">{t('package_state.unknown')}</span>
        {/if}
      {/snippet}
    </Stations>
    <div class="quiet">
      <button class="link danger" onclick={remove}>{t('packages.remove_action')}</button>
    </div>
  {/if}
{/if}

<style>
  .add {
    margin-top: 14px;
  }
</style>
