<!-- Can something be lost today? Then what is left to do. -->
<script lang="ts">
  import type { Message } from '../lib/agent';
  import { backupLine, chosen, firstSteps, headline, toDo } from '../lib/home';
  import { t } from '../lib/i18n';
  import { activeMachines } from '../lib/overview';
  import { hrefOf } from '../lib/routes';
  import { dayText } from '../lib/when';
  import Disk from './Disk.svelte';
  import FirstSteps from './FirstSteps.svelte';
  import Head from './Head.svelte';
  import MachineState from './MachineState.svelte';
  import type { Team } from './team.svelte';
  import Traffic from './Traffic.svelte';

  let { team }: { team: Team } = $props();

  const say = (message: Message) => t(message.key, message.values);

  const steps = $derived(firstSteps(team.hasKey, team.machines, team.projects, team.safety));
  const main = $derived(headline(team.verdict, team.safety, team.machines));
  const todo = $derived([...main.rest, ...team.verdict.others]);
  const left = $derived(chosen(team.safety));
  const active = $derived(activeMachines(team.machines));
  const backup = $derived(backupLine(team.backups, team.now));
  const checks = $derived(team.backups?.checks);
</script>

{#if steps}
  <FirstSteps {team} {steps} />
{:else}
  <div class="answer" aria-live="polite">
    <Head title={say(main.title)} intro={main.help.map(say).join(' ')} />
    {#if main.action}
      <a class="button" href={hrefOf(main.action.route)}>{say(main.action.text)}</a>
    {/if}
    {#if left}
      <p class="left muted">
        {say(left.text)}
        <a href={hrefOf(left.route)}>{t('home.see_offloaded', left.text.values)}</a>
      </p>
    {/if}
  </div>

  {#if todo.length > 0}
    <h2 class="part">{t('home.to_do')}</h2>
    <ul class="plain lines">
      {#each todo as item, index (index)}
        {const { text, route, why } = $derived(toDo(item, team.machines))}
        <li>
          <span>
            {say(text)}
            {#if why}<br /><small>{say(why)}</small>{/if}
          </span>
          {#if route}<a href={hrefOf(route)}>{t('common.see')}</a>{/if}
        </li>
      {/each}
    </ul>
  {/if}
{/if}

{#if active.length > 0}
  <h2 class="part">{t('machines.title')}</h2>
  <table class="lines">
    <thead class="sr">
      <tr>
        <th>{t('machines.name')}</th>
        <th>{t('machines.state')}</th>
        <th>{t('machines.disk')}</th>
      </tr>
    </thead>
    <tbody>
      {#each active as machine (machine.id)}
        <tr>
          <td class="name">
            <a href={hrefOf({ page: 'machine', id: machine.id })}>{machine.name}</a>
          </td>
          <td class="state">
            <MachineState {team} {machine} />
          </td>
          <td class="n">
            <Disk state={team.safety?.machines.find((one) => one.id === machine.id)} />
          </td>
        </tr>
      {/each}
    </tbody>
  </table>
{/if}

{#if !steps}
  <div class="known muted">
    {#if backup}
      <p>
        {say(backup)}
        {#if checks && checks.never > 0}
          {t('home.checking', { n: checks.never, total: checks.files })}
        {:else if checks?.oldest}
          {t('home.checked', { day: dayText(checks.oldest, team.now) })}
        {/if}
      </p>
    {/if}
    <p>{t('home.known')}</p>
  </div>
  {#if team.traffic.length > 0 || team.cache}
    <Traffic months={team.traffic} cache={team.cache} />
  {/if}
{/if}

<style>
  .answer :global(.head) {
    margin-bottom: 0;
  }
  .answer :global(h1) {
    max-width: 22ch;
    font-size: 30px;
    text-wrap: balance;
  }
  .answer :global(.head p) {
    margin-top: 10px;
  }
  .answer .button {
    margin-top: 16px;
  }
  .left {
    max-width: 75ch;
    margin-top: 16px;
  }
  .lines li {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: space-between;
    gap: 4px 16px;
  }
  li > span {
    flex: 1 1 260px;
    max-width: 75ch;
  }
  .name {
    width: 27%;
  }
  .name a {
    text-decoration-color: transparent;
  }
  .name a:hover {
    text-decoration-color: currentColor;
  }
  .known {
    display: grid;
    gap: 6px;
    margin: 20px 0 24px;
  }
  .known p {
    max-width: 75ch;
  }
  @media (max-width: 640px) {
    .name {
      width: auto;
      grid-column: 1 / -1;
    }
  }
</style>
