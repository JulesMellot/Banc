<!-- Whether the workstations free by themselves the projects that are archived.
     It deletes files on them: only a signed publication allows it. -->
<script lang="ts">
  import { t } from '../lib/i18n';
  import { Editing } from './editing.svelte';
  import Head from './Head.svelte';
  import SaveBar from './SaveBar.svelte';
  import type { Team } from './team.svelte';

  let { team }: { team: Team } = $props();

  // svelte-ignore state_referenced_locally
  const editing = new Editing(team, () => ({
    alone: team.manifest?.draft.limits?.free_archived ?? false,
  }));

  async function save(event: SubmitEvent) {
    event.preventDefault();
    const { alone } = $state.snapshot(editing.value);
    await editing.save(() =>
      team.saveDraft((draft) => ({
        ...draft,
        limits: { ...draft.limits, free_archived: alone },
      })),
    );
  }
</script>

<Head
  title={t('packages.free_archived')}
  intro={t('packages.free_archived_intro')}
  back={{ page: 'software', text: t('nav.software') }}
/>
<form onsubmit={save}>
  <label class="check">
    <input type="checkbox" bind:checked={editing.value.alone} onchange={editing.touch} />
    {t('packages.free_archived_label')}
  </label>
  <p class="muted">{t('packages.free_archived_hint')}</p>
  <SaveBar {editing} />
</form>
