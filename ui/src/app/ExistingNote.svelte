<!-- In a project begun without Banc: what keeps it from being whole here. -->
<script lang="ts">
  import { untrack } from 'svelte';

  import type { Commands } from '../lib/agent';
  import type { Project } from '../lib/api';
  import { stageNote, type ExistingAnswer } from '../lib/existing';
  import { t } from '../lib/i18n';

  let {
    banc,
    project,
    shown,
    disabled,
    onSee,
  }: {
    banc: Commands;
    project: Project;
    shown: boolean;
    disabled: boolean;
    onSee: () => void;
  } = $props();

  let answer = $state<ExistingAnswer | null>(null);
  const note = $derived(stageNote(answer));
  const isPartial = $derived(answer?.state === 'known' && answer.stage === 'partial');

  async function look(name: string) {
    // Nothing to say about most projects, nor without an answer.
    answer = await banc.existingProject(name, { step: 'status' }).catch(() => null);
  }

  $effect(() => {
    if (shown) {
      const name = project.name;
      untrack(() => void look(name));
    }
  });
</script>

{#if note}
  <div class="note">
    <p>{t(note.key, note.values)}</p>
    <div class="actions">
      <button onclick={onSee} {disabled}>
        {t(isPartial ? 'existing.note.see' : 'existing.resume')}
      </button>
    </div>
  </div>
{/if}

<style>
  .note {
    margin-top: 16px;
  }
</style>
