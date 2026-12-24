<!-- Who is in the team, on which machine, and who is invited. -->
<script lang="ts">
  import { api, type InviteRow } from '../lib/api';
  import { inSentence } from '../lib/format';
  import { presenceOf, troubles } from '../lib/home';
  import { t } from '../lib/i18n';
  import { pastOf, teamOf, type Row } from '../lib/people';
  import { hrefOf } from '../lib/routes';
  import { whenText } from '../lib/when';
  import Disk from './Disk.svelte';
  import Head from './Head.svelte';
  import MachineState from './MachineState.svelte';
  import type { Team } from './team.svelte';

  let { team }: { team: Team } = $props();

  const rows = $derived(teamOf(team.machines, team.invites));
  const past = $derived(pastOf(team.machines, team.invites));
  const hasNas = $derived(
    rows.shared.some(
      (row) => (row.of === 'machine' ? row.machine.role : row.invite.machine_role) === 'depot',
    ),
  );

  async function cancel(invite: InviteRow) {
    if (
      await team.asking.ask(
        t('invites.revoke_title', { name: invite.user_name }),
        t('invites.revoke_confirm'),
        'invites.revoke',
        true,
      )
    ) {
      await team.change(() => api.revokeInvite(invite.id));
    }
  }
</script>

{#snippet invited(invite: InviteRow)}
  <span class="warn">{t('people.invited')}</span>
  <span class="muted">
    {t('people.valid', { when: whenText(invite.expires_at, team.now) })}
  </span>
{/snippet}

{#snippet cancelling(invite: InviteRow)}
  <button class="link" onclick={() => cancel(invite)}>{t('invites.revoke')}</button>
{/snippet}

{#snippet lines(list: Row[])}
  <table class="lines">
    <thead>
      <tr>
        <th class="first">{t('people.person')}</th>
        <th class="second">{t('invites.person_role')}</th>
        <th>{t('machines.name')}</th>
        <th><span class="sr">{t('invites.revoke')}</span></th>
      </tr>
    </thead>
    <tbody>
      {#each list as row (row.key)}
        {@const { person_role, user_name } = row.of === 'machine' ? row.machine : row.invite}
        <tr>
          <td class="first">
            <strong class:sr={row.again}>{user_name}</strong>
          </td>
          <td class="second">
            {#if !row.again}{t(`person_role.${person_role}`)}{/if}
          </td>
          {#if row.of === 'machine'}
            {@const { machine } = row}
            {@const presence = presenceOf(machine, team.now)}
            {@const found = troubles(
              machine,
              team.grid.find((one) => one.machine_id === machine.id),
              team.safety?.machines.find((one) => one.id === machine.id),
              team.manifest?.published?.version ?? null,
            )}
            <td class="machine">
              <a href={hrefOf({ page: 'machine', id: machine.id })}>{machine.name}</a>
              <span class="muted">
                {t(`os.${machine.os}`)}, {inSentence(t(presence.text.key, presence.text.values))}
              </span>
              {#if found[0]}
                <span class={found[0].tone}>{t(found[0].text.key, found[0].text.values)}</span>
              {/if}
            </td>
            <td></td>
          {:else}
            <td class="machine">
              {@render invited(row.invite)}
            </td>
            <td class="n">
              {@render cancelling(row.invite)}
            </td>
          {/if}
        </tr>
      {/each}
    </tbody>
  </table>
{/snippet}

<Head title={t('nav.team')}>
  {#if team.hasKey}
    <a class="primary button" href={hrefOf({ page: 'invite' })}>{t('people.invite')}</a>
  {/if}
</Head>

{#if !team.hasKey}<p class="wide needs">{t('invites.need_key')}</p>{/if}
{#if rows.people.length > 0}
  {@render lines(rows.people)}
{:else}
  <p class="muted wide">{t('people.empty')}</p>
{/if}

<div class="part">
  <h2>{t('people.shared')}</h2>
  {#if team.hasKey && !hasNas}
    <a href={hrefOf({ page: 'invite_nas' })}>{t('home.invite_nas')}</a>
  {/if}
</div>
{#if !hasNas}<p class="wide">{t('people.no_nas')}</p>{/if}
{#if rows.shared.length > 0}
  <table class="lines">
    <thead class="sr">
      <tr>
        <th>{t('machines.name')}</th>
        <th>{t('machines.state')}</th>
        <th>{t('machines.disk')}</th>
      </tr>
    </thead>
    <tbody>
      {#each rows.shared as row (row.key)}
        <tr>
          {#if row.of === 'machine'}
            {@const { machine } = row}
            <td class="shared">
              <a href={hrefOf({ page: 'machine', id: machine.id })}>{machine.name}</a>
              {#if machine.role === 'render'}<small>{t('machine_role.render')}</small>{/if}
            </td>
            <td><MachineState {team} {machine} /></td>
            <td class="n">
              <Disk state={team.safety?.machines.find((one) => one.id === machine.id)} />
            </td>
          {:else}
            <td class="shared"><strong>{t(`machine_role.${row.invite.machine_role}`)}</strong></td>
            <td class="machine">{@render invited(row.invite)}</td>
            <td class="n">{@render cancelling(row.invite)}</td>
          {/if}
        </tr>
      {/each}
    </tbody>
  </table>
{/if}

<div class="quiet">
  {#if hasNas && team.hasKey}
    <a href={hrefOf({ page: 'invite_nas' })}>{t('people.another_nas')}</a>
  {/if}
  {#if past.machines.length + past.invites.length > 0}
    <a href={hrefOf({ page: 'past' })}>{t('people.past')}</a>
  {/if}
</div>

<style>
  .needs {
    margin-bottom: 18px;
  }
  .first {
    width: 22%;
  }
  .second {
    width: 20%;
  }
  .shared {
    width: 42%;
  }
  /* Each part wraps as a whole on a phone. */
  .machine > * {
    display: inline-block;
    margin-right: 8px;
  }
  @media (max-width: 640px) {
    .first,
    .second {
      width: auto;
    }
    .machine {
      grid-column: 1;
    }
    .shared {
      width: auto;
      grid-column: 1 / -1;
    }
  }
</style>
