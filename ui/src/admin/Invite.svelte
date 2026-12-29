<!-- An invitation, for a person or for the NAS. Its link is shown once. -->
<script lang="ts">
  import Fold from '../app/Fold.svelte';
  import {
    api,
    PERSON_ROLES,
    type InviteCreated,
    type MachineRole,
    type PersonRole,
  } from '../lib/api';
  import { t } from '../lib/i18n';
  import { hrefOf } from '../lib/routes';
  import { whenText } from '../lib/when';
  import Head from './Head.svelte';
  import type { Team } from './team.svelte';

  let { team, nas }: { team: Team; nas: boolean } = $props();

  const MACHINES: MachineRole[] = ['workstation', 'render'];

  // svelte-ignore state_referenced_locally
  let name = $state(nas ? t('machine_role.depot') : '');
  let role = $state<PersonRole>('editor');
  let machine = $state<MachineRole>('workstation');
  let created = $state<InviteCreated | null>(null);
  let copied = $state('');
  let busy = $state(false);

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    await team.change(async () => {
      created = await api.createInvite({
        user_name: name,
        person_role: role,
        machine_role: nas ? 'depot' : machine,
      });
    });
    busy = false;
  }

  async function copy(field: string, text: string) {
    try {
      await navigator.clipboard.writeText(text);
      copied = field;
    } catch {
      // The browser said no: the text is on the screen, to select.
      copied = '';
    }
  }
</script>

{#snippet secret(field: 'link' | 'key' | 'server', value: string)}
  <div class="secret">
    <strong>{t(`invites.${field}`)}</strong>
    <code translate="no">{value}</code>
    <button class={{ primary: field === 'link' }} onclick={() => copy(field, value)}>
      {t(copied === field ? 'common.copied' : field === 'link' ? 'invites.copy' : 'common.copy')}
    </button>
  </div>
{/snippet}

<Head
  title={t(nas ? 'home.invite_nas' : 'people.invite')}
  intro={created ? undefined : t(nas ? 'invites.nas_intro' : 'invites.intro')}
  back={{ page: 'team', text: t('nav.team') }}
/>

{#if !team.hasKey}
  <p class="wide">{t('invites.need_key')}</p>
{:else if created}
  <div class="stack created" aria-live="polite">
    <p>
      {t(nas ? 'invites.created_nas' : 'invites.created', { name: created.invite.user_name })}
      <strong>
        {t('invites.once', { when: whenText(created.invite.expires_at, team.now) })}
      </strong>
    </p>
    {#if created.page_missing}<p class="warn">{t('invites.page_missing')}</p>{/if}
    {@render secret('link', created.link)}
    <Fold title={t('invites.by_hand')}>
      <div class="stack">
        <p class="muted">{t('invites.by_hand_help')}</p>
        {@render secret('server', created.server)}
        {@render secret('key', created.key)}
      </div>
    </Fold>
    <div class="actions">
      <a class="button" href={hrefOf({ page: 'team' })}>{t('invites.done')}</a>
      {#if !nas}
        <button class="link" onclick={() => ((created = null), (name = ''), (copied = ''))}>
          {t('invites.another')}
        </button>
      {/if}
    </div>
  </div>
{:else}
  <form onsubmit={submit}>
    <label>
      {t(nas ? 'invites.nas_name' : 'invites.user_name')}
      <input bind:value={name} required maxlength="64" autocomplete="off" />
    </label>
    {#if !nas}
      <label>
        {t('invites.person_role')}
        <select bind:value={role}>
          {#each PERSON_ROLES as one (one)}<option value={one}>
              {t(`person_role.${one}`)}
            </option>{/each}
        </select>
        <small>{t(`invites.role.${role}`)}</small>
      </label>
      <label>
        {t('invites.machine_role')}
        <select bind:value={machine}>
          {#each MACHINES as one (one)}
            <option value={one}>{t(`machine_role.${one}`)}</option>
          {/each}
        </select>
        {#if machine === 'render'}<small>{t('invites.render_help')}</small>{/if}
      </label>
    {/if}
    <div class="actions">
      <button type="submit" class="primary" disabled={busy || name.trim() === ''} aria-busy={busy}>
        {t(busy ? 'invites.working' : 'invites.submit')}
      </button>
      {#if !nas}<a href={hrefOf({ page: 'invite_nas' })}>{t('invites.for_nas')}</a>{/if}
    </div>
  </form>
{/if}

<style>
  .created {
    gap: 18px;
    max-width: 640px;
  }
  .created > :global(details) {
    width: 100%;
  }
  .secret {
    display: grid;
    gap: 8px;
    justify-items: start;
    width: 100%;
  }
  code {
    width: 100%;
    padding: 9px 11px;
    background: var(--side);
    border: 1px solid var(--line);
    border-radius: var(--radius);
    user-select: all;
  }
</style>
