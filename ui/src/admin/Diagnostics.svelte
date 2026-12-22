<script lang="ts">
  import {
    api,
    ApiError,
    components,
    diagnosticsUrl,
    levels,
    type DiagnosticFilter,
    type Journal,
    type Machine,
  } from '../lib/api';
  import { errorMessage } from '../lib/format';
  import { hasMessage, t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';

  let {
    machines,
    onSessionExpired,
  }: {
    machines: Machine[];
    onSessionExpired: () => void;
  } = $props();

  let filter = $state<DiagnosticFilter>({});
  let before = $state<number | undefined>();
  let journal = $state<Journal | null>(null);
  let error = $state('');
  let live = $state(true);
  const filtered = $derived(Boolean(filter.machine_id || filter.component || filter.level));
  const names = $derived(new Map(machines.map((m) => [m.id, m.name])));
  const clock = new Intl.DateTimeFormat('fr-FR', {
    day: '2-digit',
    month: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
  });
  const label = (code: string) => {
    const key = `diagnostics.code.${code}`;
    return hasMessage(key) ? t(key) : code;
  };

  $effect(() => {
    const query = { ...filter, before };
    // Parent refresh also replaces the machine list.
    void machines;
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
          onSessionExpired();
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

<section>
  <div class="top">
    <div>
      <h2>{t('diagnostics.title')}</h2>
      <small>{t('diagnostics.privacy')}</small>
    </div>
    <a class="download" href={diagnosticsUrl(filter, true)} download>
      {t(filtered ? 'diagnostics.export_filtered' : 'diagnostics.export')}
    </a>
  </div>
  <div class="filters">
    <label>
      {t('machines.name')}
      <select bind:value={filter.machine_id} onchange={() => (before = undefined)}>
        <option value={undefined}>{t('diagnostics.all_machines')}</option>
        {#each machines as machine (machine.id)}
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
    <button
      class="ghost"
      disabled={!filtered}
      onclick={() => {
        filter = {};
        before = undefined;
      }}
    >
      {t('diagnostics.clear')}
    </button>
  </div>
  {#if journal}
    {@const storage = journal.storage}
    <div class="storage">
      <strong>{t('diagnostics.catalog')}</strong>
      <span>{t('diagnostics.files', { count: storage.files, size: fileSize(storage.bytes) })}</span>
      <span>{t('diagnostics.depot', { count: storage.at_depot })}</span>
      <span class:warning={storage.single_copy > 0}>
        {t('diagnostics.single_copy', { count: storage.single_copy })}
      </span>
    </div>
  {/if}
</section>

{#if error}<p class="banner" role="alert">{error}</p>{/if}
<section class="journal">
  <div class="bar">
    <small>{t('diagnostics.retention')}</small>
    {#if before !== undefined}
      <button class="small" onclick={() => (before = undefined)}>{t('diagnostics.latest')}</button>
    {:else}
      <label class="live">
        <input type="checkbox" bind:checked={live} />{t('diagnostics.live')}
      </label>
    {/if}
  </div>
  {#if journal === null}
    {#if !error}<p class="empty">{t('common.loading')}</p>{/if}
  {:else if journal.events.length === 0}
    <p class="empty">{t('diagnostics.empty')}</p>
  {:else}
    <div class="scroll">
      <table>
        <thead>
          <tr>
            <th>{t('diagnostics.received')}</th>
            <th>{t('diagnostics.component')}</th>
            <th>{t('diagnostics.level')}</th>
            <th>{t('diagnostics.event')}</th>
          </tr>
        </thead>
        <tbody>
          {#each journal.events as row (row.id)}
            <tr>
              <td class="time">
                {clock.format(row.received_at * 1000)}<br /><small>#{row.id}</small>
              </td>
              <td>
                {t(`diagnostics.component.${row.component}`)}
                {#if row.machine_id !== null}
                  <br /><small>{names.get(row.machine_id) ?? ''} #{row.machine_id}</small>
                {/if}
              </td>
              <td>
                <span
                  class="pill"
                  class:bad={row.level === 'error'}
                  class:warn={row.level === 'warn'}
                >
                  {t(`diagnostics.level.${row.level}`)}
                </span>
              </td>
              <td>
                <details>
                  <summary>
                    {label(row.code)}
                    {#if row.fault}<code>{row.fault}</code>{/if}
                    {#if row.bytes !== undefined}<small> · {fileSize(row.bytes)}</small>{/if}
                    {#if row.relayed !== undefined}<small>
                        · {t(row.relayed ? 'diagnostics.relay' : 'diagnostics.direct')}
                      </small>{/if}
                    {#if row.elapsed_ms !== undefined}<small> · {row.elapsed_ms} ms</small>{/if}
                    {#if row.dropped > 0}<small class="warning">
                        {t('diagnostics.dropped', { count: row.dropped })}
                      </small>{/if}
                  </summary>
                  <pre>{JSON.stringify(row, null, 2)}</pre>
                </details>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
    {#if journal.more}
      <div class="bar">
        <button onclick={() => (before = journal?.events.at(-1)?.id)}>
          {t('diagnostics.older')}
        </button>
      </div>
    {/if}
  {/if}
</section>

<style>
  .top,
  .bar,
  .storage,
  .filters,
  .live {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.75rem;
  }
  .top,
  .bar {
    justify-content: space-between;
  }
  .top div {
    flex: 1 1 19rem;
  }
  .download {
    background: var(--accent);
    color: var(--accent-text);
    text-decoration: none;
    padding: 0.5rem 0.9rem;
    font-weight: 600;
    border-radius: var(--radius-sm);
  }
  .download:hover {
    background: var(--accent-hover);
  }
  .filters {
    margin-top: 1rem;
    align-items: flex-end;
  }
  .filters label {
    flex: 1 1 10rem;
  }
  .storage {
    margin-top: 1rem;
    border-top: 1px solid var(--border);
    padding-top: 0.85rem;
    color: var(--text-2);
    font-variant-numeric: tabular-nums;
  }
  .journal {
    padding: 0;
    overflow: hidden;
  }
  .bar {
    padding: 0.85rem 1.25rem;
  }
  .live {
    gap: 0.4rem;
    font-size: 0.84rem;
  }
  .scroll {
    overflow-x: auto;
  }
  .time {
    white-space: nowrap;
  }
  td {
    vertical-align: top;
  }
  td:last-child {
    width: 50%;
    min-width: 15rem;
  }
  .warning {
    color: var(--warn);
    font-weight: 600;
  }
  summary {
    cursor: pointer;
  }
  pre {
    background: var(--sunken);
    padding: 0.65rem;
    border-radius: var(--radius-sm);
    font: 0.8rem var(--mono);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
</style>
