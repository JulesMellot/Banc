<!-- The day the whole team changes its version of Resolve: planned, then followed. -->
<script lang="ts">
  import { onMount } from 'svelte';

  import { api, type PackageBuild, type SwitchoverStatus } from '../lib/api';
  import { t } from '../lib/i18n';
  import { withoutChange } from '../lib/software';
  import { fromInput, isLive, toInput } from '../lib/switchover';
  import { Editing } from './editing.svelte';
  import Head from './Head.svelte';
  import ResolveInstallers from './ResolveInstallers.svelte';
  import SaveBar from './SaveBar.svelte';
  import SwitchoverSteps from './SwitchoverSteps.svelte';
  import type { Team } from './team.svelte';
  import type { Uploads } from './uploads.svelte';

  let { team, uploads }: { team: Team; uploads: Uploads } = $props();

  let status = $state<SwitchoverStatus | null>(null);

  const change = $derived(status?.change ?? null);
  /** The published list still holds the date of a change: it is not over. */
  const published = $derived(team.manifest?.published?.manifest.resolve_next !== undefined);
  const shown = $derived(change !== null && (isLive(change) || published));
  const planned = $derived(team.manifest?.draft.resolve_next);

  // svelte-ignore state_referenced_locally
  const editing = new Editing(team, () => {
    const next = team.manifest?.draft.resolve_next;
    return {
      version: next?.resolve.version ?? '',
      date: next ? toInput(next.at) : '',
      installers: structuredClone($state.snapshot(next?.resolve.builds ?? [])) as PackageBuild[],
      allowDowngrade: next?.resolve.allow_downgrade ?? false,
    };
  });
  const plan = $derived(editing.value);

  async function save(event: SubmitEvent) {
    event.preventDefault();
    const { version, date, installers, allowDowngrade } = $state.snapshot(editing.value);
    const at = fromInput(date);
    if (at === null || version.trim() === '') {
      return;
    }
    const resolve = {
      version: version.trim(),
      builds: installers,
      allow_downgrade: allowDowngrade,
    };
    await editing.save(() =>
      team.saveDraft((draft) => ({ ...draft, resolve_next: { at, resolve } })),
    );
  }

  /** Until it is signed, the workstations keep the plan they have. */
  async function giveUp() {
    editing.touched = false;
    await editing.save(() => team.saveDraft(withoutChange));
  }

  onMount(() => {
    void team.attempt(async () => {
      status = await api.switchover();
    });
  });
</script>

<Head
  title={t('switchover.title')}
  intro={shown ? undefined : t('packages.next_hint')}
  back={{ page: 'software', text: t('nav.software') }}
/>

{#if shown && status && change}
  <SwitchoverSteps {team} {status} {change} onStatus={(next) => (status = next)} />
  <h2 class="part">{t('switchover.plan_title')}</h2>
{/if}

<form class="page" onsubmit={save}>
  <div class="fields">
    <label>
      {t('packages.next_version')}
      <input
        bind:value={plan.version}
        oninput={editing.touch}
        required
        pattern={'[0-9]+([.][0-9]+){1,2}'}
        autocomplete="off"
        spellcheck="false"
        placeholder={t('switchover.version_example')}
      />
    </label>
    <label>
      {t('packages.next_date')}
      <input type="datetime-local" bind:value={plan.date} oninput={editing.touch} required />
    </label>
  </div>
  <ResolveInstallers
    files={team.files}
    {uploads}
    installers={plan.installers}
    allowDowngrade={plan.allowDowngrade}
    onInstallers={(next) => ((plan.installers = next), editing.touch())}
    onDowngrade={(allow) => ((plan.allowDowngrade = allow), editing.touch())}
  />
  <SaveBar {editing} disabled={uploads.sending !== null} />
</form>
{#if planned}
  <div class="quiet">
    <button class="link" onclick={giveUp} disabled={editing.saving}>
      {t('switchover.remove')}
    </button>
    <small>{t('switchover.remove_help')}</small>
  </div>
{/if}
