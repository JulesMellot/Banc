<script lang="ts">
  import { onMount } from 'svelte';

  import { api, type SwitchoverAction, type SwitchoverStatus } from '../lib/api';
  import { nowSeconds } from '../lib/format';
  import { t } from '../lib/i18n';
  import { dateText, fromInput, machineState, toInput, trouble } from '../lib/switchover';

  /** How often an open page looks at a change that is not over. */
  const LOOK_EVERY_MS = 5000;

  let {
    published,
    attempt,
    onChanged,
  }: {
    /** The published manifest still holds the date of a change. */
    published: boolean;
    attempt: (action: () => Promise<void>) => Promise<boolean>;
    onChanged: () => Promise<void>;
  } = $props();

  let status = $state<SwitchoverStatus | null>(null);
  let later = $state('');
  let busy = $state(false);

  const change = $derived(status?.change ?? null);
  const over = $derived(change === null || ['done', 'cancelled'].includes(change.step));
  const problems = $derived(change && status?.library ? trouble(change) : []);

  function take(next: SwitchoverStatus) {
    const before = change?.step;
    status = next;
    // The draft follows the end of a change.
    if (before && before !== next.change?.step && over) {
      void onChanged();
    }
  }

  async function act(action: SwitchoverAction) {
    busy = true;
    const ok = await attempt(async () => take(await api.changeSwitchover(action)));
    if (!ok) {
      // It went on meanwhile: show where it is.
      take(
        await api
          .switchover()
          .catch(() => status ?? { library: false, change: null, machines: [] }),
      );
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

  function ask(question: string, action: SwitchoverAction) {
    if (window.confirm(question)) {
      void act(action);
    }
  }

  onMount(() => {
    void attempt(async () => take(await api.switchover()));
    const timer = setInterval(() => {
      if (!over && !busy) {
        // Silent: the server may be restarting.
        api.switchover().then(take, () => undefined);
      }
    }, LOOK_EVERY_MS);
    return () => clearInterval(timer);
  });
</script>

{#if status && change && (!over || published)}
  <section>
    <h2>{t('switchover.title')}</h2>
    <p aria-live="polite">
      {t(`switchover.step.${change.step}`, {
        version: change.version,
        from: change.from ?? '…',
        date: dateText(change.upgraded_at ?? change.starts_at),
        machine: change.upgrader ?? '…',
      })}
    </p>
    {#if !status.library && change.step === 'planned'}<p>{t('switchover.no_library')}</p>{/if}
    {#if problems.length > 0}
      <p class="banner">
        {problems.map((key) => t(key)).join(' ')}
      </p>
    {/if}
    {#if change.turn_lost}<p class="banner warn">{t('switchover.turn_lost')}</p>{/if}
    {#if change.dump}<p>{t('switchover.dump', { name: change.dump })}</p>{/if}

    {#if change.step === 'done'}
      <h3>{t('switchover.after')}</h3>
      <ol>
        <li>{t('switchover.after_check')}</li>
        <li>{t('switchover.after_publish', { version: change.version })}</li>
      </ol>
    {/if}

    {#if status.machines.length > 0 && change.step !== 'cancelled'}
      <div class="scroll">
        <table>
          <thead>
            <tr>
              <th>{t('switchover.machine')}</th>
              <th>{t('switchover.resolve')}</th>
              <th>{t('switchover.state')}</th>
            </tr>
          </thead>
          <tbody>
            {#each status.machines as machine (machine.id)}
              {@const state = machineState(change, machine)}
              <tr>
                <td>{machine.name}<br /><small>{machine.user}</small></td>
                <td>{machine.resolve ?? t('switchover.absent')}</td>
                <td>
                  <span
                    class="pill"
                    class:ok={state === 'updated' || state === 'ready'}
                    class:warn={state === 'blocked' || state === 'too_early'}
                    class:accent={state === 'in_library' && change.step === 'closing'}
                  >
                    {t(`switchover.machine_state.${state}`)}
                  </span>
                  {#if !machine.connected}<small>{t('switchover.offline')}</small>{/if}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}

    <div class="actions">
      {#if change.step === 'planned' && change.failure}
        <button onclick={() => act({ action: 'retry' })} disabled={busy}>
          {t('switchover.retry')}
        </button>
      {/if}
      {#if change.step === 'upgrading'}
        <button
          onclick={() => ask(t('switchover.confirm_question'), { action: 'confirm' })}
          disabled={busy}
        >
          {t('switchover.confirm')}
        </button>
        <small>{t('switchover.confirm_hint')}</small>
      {/if}
      {#if change.can_be_undone}
        <form onsubmit={postpone}>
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
        </form>
        <button
          class="ghost danger"
          onclick={() => ask(t('switchover.cancel_confirm'), { action: 'cancel' })}
          disabled={busy}
        >
          {t('switchover.cancel')}
        </button>
      {/if}
    </div>
  </section>
{/if}

<style>
  .actions,
  form {
    display: flex;
    flex-wrap: wrap;
    align-items: end;
    gap: 0.75rem;
  }
  form {
    margin: 0;
  }
</style>
