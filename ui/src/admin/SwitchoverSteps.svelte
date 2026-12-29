<!-- Where the change of version is, and what an admin can do about it. -->
<script lang="ts">
  import { onMount } from 'svelte';

  import {
    api,
    type SwitchoverAction,
    type SwitchoverChange,
    type SwitchoverStatus,
  } from '../lib/api';
  import { nowSeconds } from '../lib/format';
  import { t, type MessageKey } from '../lib/i18n';
  import {
    dateText,
    fromInput,
    isLive,
    machineState,
    toInput,
    trouble,
    type MachineState,
  } from '../lib/switchover';
  import type { Team } from './team.svelte';

  /** How often an open page looks at a change that is not over. */
  const LOOK_EVERY_MS = 5000;

  let {
    team,
    status,
    change,
    onStatus,
  }: {
    team: Team;
    status: SwitchoverStatus;
    change: SwitchoverChange;
    onStatus: (status: SwitchoverStatus) => void;
  } = $props();

  let later = $state('');
  let busy = $state(false);

  const problems = $derived(status.library ? trouble(change) : []);

  function take(next: SwitchoverStatus) {
    const before = change.step;
    onStatus(next);
    // The draft follows the end of a change.
    if (next.change && before !== next.change.step && !isLive(next.change)) {
      void team.read();
    }
  }

  async function act(action: SwitchoverAction) {
    busy = true;
    if (!(await team.attempt(async () => take(await api.changeSwitchover(action))))) {
      // It went on meanwhile: show where it is.
      await api.switchover().then(take, () => undefined);
    }
    busy = false;
  }

  async function postpone(event: SubmitEvent) {
    event.preventDefault();
    const to = fromInput(later);
    if (to !== null) {
      await act({ action: 'postpone', to });
      later = '';
    }
  }

  async function ask(title: MessageKey, text: MessageKey, action: SwitchoverAction, bad = false) {
    if (await team.asking.ask(t(title), t(text), title, bad)) {
      await act(action);
    }
  }

  function toneOf(state: MachineState): string {
    if (state === 'updated' || state === 'ready') {
      return 'ok';
    }
    const waits = state === 'in_library' && change.step === 'closing';
    return state === 'blocked' || state === 'too_early' || waits ? 'warn' : 'muted';
  }

  onMount(() => {
    const timer = setInterval(() => {
      if (isLive(change) && !busy) {
        // Silent: the server may be restarting.
        api.switchover().then(take, () => undefined);
      }
    }, LOOK_EVERY_MS);
    return () => clearInterval(timer);
  });
</script>

<div class="stack">
  <p aria-live="polite" class="step">
    {t(`switchover.step.${change.step}`, {
      version: change.version,
      from: change.from ?? '…',
      date: dateText(change.upgraded_at ?? change.starts_at),
      machine: change.upgrader ?? '…',
    })}
  </p>
  {#if !status.library && change.step === 'planned'}
    <p class="muted">{t('switchover.no_library')}</p>
  {/if}
  {#if problems.length > 0}
    <p role="alert">{problems.map((key) => t(key)).join(' ')}</p>
  {/if}
  {#if change.turn_lost}<p class="warn">{t('switchover.turn_lost')}</p>{/if}
  {#if change.dump}<p>{t('switchover.dump', { name: change.dump })}</p>{/if}

  {#if change.step === 'done'}
    <h2>{t('switchover.after')}</h2>
    <ol>
      <li>{t('switchover.after_check')}</li>
      <li>{t('switchover.after_publish', { version: change.version })}</li>
    </ol>
  {/if}

  {#if change.step === 'planned' && change.failure}
    <button onclick={() => act({ action: 'retry' })} disabled={busy}>
      {t('switchover.retry')}
    </button>
  {/if}
  {#if change.step === 'upgrading'}
    <button
      onclick={() =>
        ask('switchover.confirm', 'switchover.confirm_question', { action: 'confirm' })}
      disabled={busy}
    >
      {t('switchover.confirm')}
    </button>
    <small>{t('switchover.confirm_hint')}</small>
  {/if}
</div>

{#if status.machines.length > 0 && change.step !== 'cancelled'}
  <table class="lines stations">
    <thead>
      <tr>
        <th>{t('switchover.machine')}</th>
        <th>{t('switchover.state')}</th>
        <th class="n">{t('switchover.resolve')}</th>
      </tr>
    </thead>
    <tbody>
      {#each status.machines as machine (machine.id)}
        {const state = $derived(machineState(change, machine))}
        <tr>
          <td><strong>{machine.name}</strong> <span class="muted">{machine.user}</span></td>
          <td>
            <span class={toneOf(state)}>{t(`switchover.machine_state.${state}`)}</span>
            {#if !machine.connected}<small>({t('switchover.offline')})</small>{/if}
          </td>
          <td class="n">{machine.resolve ?? t('switchover.absent')}</td>
        </tr>
      {/each}
    </tbody>
  </table>
{/if}

{#if change.can_be_undone}
  <form class="later" onsubmit={postpone}>
    <label>
      {t('switchover.postpone_to')}
      <input
        type="datetime-local"
        bind:value={later}
        min={toInput(Math.max(change.at, nowSeconds()))}
        required
      />
    </label>
    <button type="submit" disabled={busy}>{t('switchover.postpone')}</button>
    <button
      type="button"
      class="link danger"
      onclick={() =>
        ask('switchover.cancel', 'switchover.cancel_confirm', { action: 'cancel' }, true)}
      disabled={busy}
    >
      {t('switchover.cancel')}
    </button>
  </form>
{/if}

<style>
  .step {
    font-size: 17px;
  }
  ol {
    display: grid;
    gap: 8px;
    margin: 0;
    padding-left: 20px;
    max-width: 70ch;
  }
  .stations {
    margin-top: 18px;
  }
  .later {
    display: flex;
    flex-wrap: wrap;
    align-items: end;
    gap: 10px 16px;
    max-width: none;
    margin-top: 18px;
  }
  .later button {
    min-height: 38px;
  }
</style>
