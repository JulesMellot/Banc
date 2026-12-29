<!-- What stands between a project and its archive, then the archive. -->
<script lang="ts">
  import Row from '../app/Row.svelte';
  import { api, type AdminProject } from '../lib/api';
  import {
    agreement,
    blockers,
    goodToKnow,
    offloadNote,
    toAgree,
    type Agreed,
    type ArchiveStanding,
    type Note,
  } from '../lib/archive';
  import { t } from '../lib/i18n';
  import { hrefOf } from '../lib/routes';
  import type { Team } from './team.svelte';

  let { team, project }: { team: Team; project: AdminProject } = $props();

  const nothing = (): Agreed => ({
    lost: false,
    without_version: false,
    on_proxies: false,
  });
  let standing = $state<ArchiveStanding | null>(null);
  let agreed = $state<Agreed>(nothing());
  let busy = $state(false);

  const blocked = $derived(standing ? blockers(standing) : []);
  const offload = $derived(offloadNote(team.manifest));
  const questions = $derived(standing ? toAgree(standing) : []);

  async function look() {
    busy = true;
    agreed = nothing();
    await team.attempt(async () => {
      standing = await api.archiveStanding(project.id);
    });
    busy = false;
  }

  async function archive() {
    if (!standing) {
      return;
    }
    const given = agreement(standing, agreed);
    busy = true;
    if (await team.attempt(() => api.archiveProject(project.id, given))) {
      await team.read();
    } else {
      // It changed meanwhile. The error stays: only the list is read again.
      agreed = nothing();
      standing = await api.archiveStanding(project.id).catch(() => null);
    }
    busy = false;
  }
</script>

{#snippet text(note: Note)}
  <p>{t(note.key, note.values)}</p>
  {#if note.names.length > 0}
    <details>
      <summary>{t('archive.names')}</summary>
      <ul class="plain">
        {#each note.names as name, index (index)}<li>{name}</li>{/each}
      </ul>
    </details>
  {/if}
{/snippet}

<Row title={t('archive.row')}>
  <span class="muted">{t('archive.intro')}</span>
  {#snippet action()}
    {#if standing === null}
      <button class="link" onclick={look} disabled={busy} aria-busy={busy}>
        {t('archive.action')}
      </button>
    {/if}
  {/snippet}
  {#snippet more()}
    {#if standing}
      <div class="stack" aria-live="polite">
        {#if blocked.length > 0}
          <strong>{t('archive.blocked')}</strong>
          {#each blocked as note (note.key)}<div class="warn">{@render text(note)}</div>{/each}
        {/if}
        {#each goodToKnow(standing) as note (note.key)}<div>{@render text(note)}</div>{/each}
        {#if blocked.length === 0}
          <p>
            {t(offload.key)}
            {#if offload.key === 'archive.offload.by_hand'}
              <a href={hrefOf({ page: 'offload' })}>{t('archive.offload.change')}</a>
            {/if}
          </p>
          {#each questions as { what, note } (what)}
            <div>{@render text(note)}</div>
            <label class="check">
              <input type="checkbox" bind:checked={agreed[what]} />
              {t(`archive.agree.${what}`)}
            </label>
          {/each}
        {/if}
        <div class="actions">
          {#if blocked.length > 0}
            <button onclick={look} disabled={busy} aria-busy={busy}>
              {t('archive.look_again')}
            </button>
          {:else}
            <button
              onclick={archive}
              disabled={busy || questions.some(({ what }) => !agreed[what])}
              aria-busy={busy}
            >
              {t(busy ? 'archive.working' : 'archive.confirm')}
            </button>
          {/if}
          <button class="link" onclick={() => (standing = null)} disabled={busy}>
            {t('common.cancel')}
          </button>
        </div>
      </div>
    {/if}
  {/snippet}
</Row>

<style>
  ul {
    max-height: 16rem;
    overflow-y: auto;
    font-size: 13px;
    color: var(--muted);
  }
  li {
    padding: 2px 0;
    overflow-wrap: anywhere;
  }
</style>
