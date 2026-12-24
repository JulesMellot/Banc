<script lang="ts">
  import { api, type AdminProject } from '../lib/api';
  import {
    agreement,
    blockers,
    goodToKnow,
    toAgree,
    type Agreed,
    type Note,
    type ArchiveStanding,
  } from '../lib/archive';
  import { t } from '../lib/i18n';

  let {
    project,
    attempt,
    onChanged,
  }: {
    project: AdminProject;
    attempt: (action: () => Promise<void>) => Promise<boolean>;
    onChanged: () => Promise<void>;
  } = $props();

  let standing = $state<ArchiveStanding | null>(null);
  let agreed = $state<Agreed>({ lost: false, without_version: false });
  let busy = $state(false);

  const blocked = $derived(standing ? blockers(standing) : []);
  const questions = $derived(standing ? toAgree(standing) : []);

  async function look() {
    busy = true;
    agreed = { lost: false, without_version: false };
    await attempt(async () => {
      standing = await api.archiveStanding(project.id);
    });
    busy = false;
  }

  async function archive() {
    if (!standing) return;
    busy = true;
    const given = agreement(standing, agreed);
    const ok = await attempt(() => api.archiveProject(project.id, given));
    busy = false;
    if (ok) {
      standing = null;
      await onChanged();
    } else {
      // It changed meanwhile. The error stays: only the list is read again.
      agreed = { lost: false, without_version: false };
      standing = await api.archiveStanding(project.id).catch(() => null);
    }
  }
</script>

{#snippet text(note: Note)}
  {t(note.key, note.values)}
  {#if note.names.length > 0}
    <details>
      <summary>{t('archive.names')}</summary>
      <ul>
        {#each note.names as name, index (index)}<li>{name}</li>{/each}
      </ul>
    </details>
  {/if}
{/snippet}

{#if standing === null}
  <button class="ghost small" onclick={look} disabled={busy}>{t('archive.action')}</button>
{:else}
  <div>
    <p><strong>{t('archive.title')}</strong></p>
    <p>{t('archive.intro')}</p>
    {#each blocked as note (note.key)}
      <div role="alert">{@render text(note)}</div>
    {/each}
    {#each goodToKnow(standing) as note (note.key)}<p>{@render text(note)}</p>{/each}
    {#if blocked.length > 0}
      <button class="small" onclick={look} disabled={busy}>{t('archive.look_again')}</button>
    {:else}
      {#each questions as { what, note } (what)}
        <div>{@render text(note)}</div>
        <label>
          <input type="checkbox" bind:checked={agreed[what]} />
          {t(`archive.agree.${what}`)}
        </label>
      {/each}
      <button
        class="small"
        onclick={archive}
        disabled={busy || questions.some(({ what }) => !agreed[what])}
      >
        {t('archive.confirm')}
      </button>
    {/if}
    <button class="ghost small" onclick={() => (standing = null)} disabled={busy}>
      {t('archive.cancel')}
    </button>
  </div>
{/if}

<style>
  div {
    margin: 0.4rem 0;
    white-space: normal;
    overflow-wrap: anywhere;
  }
  label {
    display: block;
    margin: 0.4rem 0;
  }
  ul {
    max-height: 12rem;
    overflow-y: auto;
  }
</style>
