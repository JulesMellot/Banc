<!-- What the server and the workstations wrote down, to look for a failure. -->
<script lang="ts">
  import { locale } from '../lib/i18n/current.svelte';

  import {
    api,
    ApiError,
    components,
    diagnosticsUrl,
    levels,
    type DiagnosticFilter,
    type Journal,
  } from '../lib/api';
  import { errorMessage } from '../lib/format';
  import { hasMessage, t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import Head from './Head.svelte';
  import type { Team } from './team.svelte';

  let { team }: { team: Team } = $props();

  let filter = $state<DiagnosticFilter>({});
  let before = $state<number | undefined>();
  let journal = $state<Journal | null>(null);
  let error = $state('');
  let live = $state(true);
  const filtered = $derived(Boolean(filter.machine_id || filter.component || filter.level));
  const names = $derived(new Map(team.machines.map((m) => [m.id, m.name])));
  const clock = $derived(
    new Intl.DateTimeFormat(locale(), {
      day: '2-digit',
      month: '2-digit',
      hour: '2-digit',
      minute: '2-digit',
      second: '2-digit',
    }),
  );
  const label = (code: string) => {
    const key = `diagnostics.code.${code}`;
    return hasMessage(key) ? t(key) : code;
  };

  $effect(() => {
    const query = { ...filter, before };
    const follow = live && before === undefined;
    let active = true;
    let timer: number | undefined;
    async function load() {
      try {
        const data = await api.diagnostics(query);
        if (!active) return;
        journal = data;
        error = '';
      } catch (e) {
        if (!active) return;
        if (e instanceof ApiError && e.status === 401) {
          team.expired();
          return;
        }
        error = errorMessage(e);
      }
      if (follow && active) timer = window.setTimeout(load, 5000);
    }
    journal = null;
    void load();
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  });
</script>

<Head
  title={t('nav.journal')}
  intro={t('diagnostics.intro')}
  back={{ page: 'settings', text: t('nav.settings') }}
>
  <a class="button" href={diagnosticsUrl(filter, true)} download>
    {t(filtered ? 'diagnostics.export_filtered' : 'diagnostics.export')}
  </a>
</Head>

<div class="filters">
  <label>
    {t('machines.name')}
    <select bind:value={filter.machine_id} onchange={() => (before = undefined)}>
      <option value={undefined}>{t('diagnostics.all_machines')}</option>
      {#each team.machines as machine (machine.id)}
        <option value={machine.id}>{machine.name} · #{machine.id}</option>
      {/each}
    </select>
  </label>
  <label>
    {t('diagnostics.component')}
    <select bind:value={filter.component} onchange={() => (before = undefined)}>
      <option value={undefined}>{t('diagnostics.all_components')}</option>
      {#each components as component (component)}
        <option value={component}>{t(`diagnostics.component.${component}`)}</option>
      {/each}
    </select>
  </label>
  <label>
    {t('diagnostics.level')}
    <select bind:value={filter.level} onchange={() => (before = undefined)}>
      <option value={undefined}>{t('diagnostics.all_levels')}</option>
      {#each levels as level (level)}
        <option value={level}>{t(`diagnostics.level.${level}`)}</option>
      {/each}
    </select>
  </label>
</div>
<div class="actions bar">
  {#if before !== undefined}
    <button class="link" onclick={() => (before = undefined)}>{t('diagnostics.latest')}</button>
  {:else}
    <label class="check">
      <input type="checkbox" bind:checked={live} />{t('diagnostics.live')}
    </label>
  {/if}
  {#if filtered}
    <button class="link" onclick={() => ((filter = {}), (before = undefined))}>
      {t('diagnostics.clear')}
    </button>
  {/if}
</div>

{#if error}<p role="alert">{error}</p>{/if}
{#if journal === null}
  {#if !error}<p class="muted" aria-live="polite">{t('common.loading')}</p>{/if}
{:else if journal.events.length === 0}
  <p class="muted">{t('diagnostics.empty')}</p>
{:else}
  <div class="scroll">
    <table class="lines">
      <thead>
        <tr>
          <th>{t('diagnostics.received')}</th>
          <th>{t('diagnostics.level')}</th>
          <th>{t('diagnostics.event')}</th>
          <th>{t('diagnostics.component')}</th>
        </tr>
      </thead>
      <tbody>
        {#each journal.events as row (row.id)}
          <tr>
            <td class="time muted" title="#{row.id}">{clock.format(row.received_at * 1000)}</td>
            <td class={row.level === 'error' ? 'bad' : row.level === 'warn' ? 'warn' : 'muted'}>
              {t(`diagnostics.level.${row.level}`)}
            </td>
            <td class="event">
              <details>
                <summary>
                  {label(row.code)}
                  {#if row.fault}<code>{row.fault}</code>{/if}
                  {#if row.bytes !== undefined}<small> · {fileSize(row.bytes)}</small>{/if}
                  {#if row.relayed !== undefined}<small>
                      · {t(row.relayed ? 'diagnostics.relay' : 'diagnostics.direct')}
                    </small>{/if}
                  {#if row.elapsed_ms !== undefined}<small> · {row.elapsed_ms} ms</small>{/if}
                  {#if row.dropped > 0}<small class="warn">
                      · {t('diagnostics.dropped', { n: row.dropped })}
                    </small>{/if}
                </summary>
                <pre>{JSON.stringify(row, null, 2)}</pre>
              </details>
            </td>
            <td class="muted">
              {t(`diagnostics.component.${row.component}`)}{#if row.machine_id !== null},
                {names.get(row.machine_id) ?? ''} #{row.machine_id}{/if}
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
  {#if journal.more}
    <p class="bar">
      <button onclick={() => (before = journal?.events.at(-1)?.id)}>
        {t('diagnostics.older')}
      </button>
    </p>
  {/if}
{/if}

<div class="stack muted foot">
  {#if journal}
    {const storage = $derived(journal.storage)}
    <p>
      {t('diagnostics.files', {
        n: storage.files,
        size: fileSize(storage.bytes),
        depot: storage.at_depot,
        single: storage.single_copy,
      })}
    </p>
  {/if}
  <p>{t('diagnostics.retention')}</p>
</div>

<style>
  .filters {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 180px), 1fr));
    gap: 12px 16px;
  }
  .bar {
    margin: 14px 0;
  }
  .time {
    white-space: nowrap;
  }
  .event {
    min-width: 240px;
  }
  @media (max-width: 640px) {
    .event {
      grid-column: 1 / -1;
      min-width: 0;
    }
  }
  summary {
    font-weight: 400;
  }
  pre {
    margin: 8px 0 4px;
    overflow-x: auto;
    font-family: var(--mono);
    font-size: 12px;
  }
  .foot {
    margin-top: 22px;
  }
</style>
