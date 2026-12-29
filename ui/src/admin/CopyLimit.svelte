<!-- From which size Banc asks before it copies an imported file. -->
<script lang="ts">
  import { t } from '../lib/i18n';
  import { Editing } from './editing.svelte';
  import Head from './Head.svelte';
  import SaveBar from './SaveBar.svelte';
  import type { Team } from './team.svelte';

  let { team }: { team: Team } = $props();

  // svelte-ignore state_referenced_locally
  const editing = new Editing(team, () => ({
    above: team.manifest?.draft.limits?.consolidation_ask_above_gb ?? null,
  }));

  async function save(event: SubmitEvent) {
    event.preventDefault();
    const { above } = $state.snapshot(editing.value);
    await editing.save(() =>
      team.saveDraft((draft) => ({
        ...draft,
        limits: { ...draft.limits, consolidation_ask_above_gb: above ?? null },
      })),
    );
  }
</script>

<Head
  title={t('packages.ask_above')}
  intro={t('packages.ask_above_intro')}
  back={{ page: 'software', text: t('nav.software') }}
/>
<form onsubmit={save}>
  <label>
    {t('packages.ask_above_label')}
    <input
      type="number"
      min="0"
      max="100000"
      step="1"
      bind:value={editing.value.above}
      oninput={editing.touch}
      placeholder="5"
    />
    <small>{t('packages.ask_above_hint')}</small>
  </label>
  <SaveBar {editing} />
</form>
