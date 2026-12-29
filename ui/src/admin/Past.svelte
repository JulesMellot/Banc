<!-- What is over: kept to know who had what. -->
<script lang="ts">
  import { t } from '../lib/i18n';
  import { pastOf } from '../lib/people';
  import { hrefOf } from '../lib/routes';
  import { whenText } from '../lib/when';
  import Head from './Head.svelte';
  import type { Team } from './team.svelte';

  let { team }: { team: Team } = $props();

  const past = $derived(pastOf(team.machines, team.invites));
</script>

<Head title={t('people.past')} back={{ page: 'team', text: t('nav.team') }} />

<h2 class="part">{t('people.past_machines')}</h2>
{#if past.machines.length === 0}
  <p class="muted">{t('people.past_none')}</p>
{:else}
  <table class="lines">
    <thead>
      <tr>
        <th>{t('machines.name')}</th>
        <th>{t('people.person')}</th>
        <th>{t('people.kind')}</th>
        <th class="n">{t('machines.revoked')}</th>
      </tr>
    </thead>
    <tbody>
      {#each past.machines as machine (machine.id)}
        <tr>
          <td><a href={hrefOf({ page: 'machine', id: machine.id })}>{machine.name}</a></td>
          <td>{machine.user_name}</td>
          <td class="muted">{t(`machine_role.${machine.role}`)}</td>
          <td class="n muted">{whenText(machine.revoked_at, team.now)}</td>
        </tr>
      {/each}
    </tbody>
  </table>
{/if}

<h2 class="part">{t('people.past_invites')}</h2>
{#if past.invites.length === 0}
  <p class="muted">{t('people.past_none')}</p>
{:else}
  <table class="lines">
    <thead>
      <tr>
        <th>{t('people.person')}</th>
        <th>{t('invites.person_role')}</th>
        <th>{t('machines.state')}</th>
        <th class="n">{t('invites.created_at')}</th>
      </tr>
    </thead>
    <tbody>
      {#each past.invites as invite (invite.id)}
        <tr>
          <td><strong>{invite.user_name}</strong></td>
          <td>
            {t(`person_role.${invite.person_role}`)}
            <small>{t(`machine_role.${invite.machine_role}`)}</small>
          </td>
          <td>{t(`invite_status.${invite.status}`)}</td>
          <td class="n muted">{whenText(invite.created_at, team.now)}</td>
        </tr>
      {/each}
    </tbody>
  </table>
{/if}
