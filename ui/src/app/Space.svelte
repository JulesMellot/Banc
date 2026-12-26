<!-- The space a project takes here, given back on a click, file by file proven. -->
<script lang="ts">
  import {
    keptGroups,
    totalSize,
    type Commands,
    type FileClass,
    type Freed,
    type FreePlan,
    type KeptFile,
    type SyncProgress,
  } from '../lib/agent';
  import { classOf, type Layout } from '../lib/folders';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import { dayText } from '../lib/when';

  let {
    banc,
    project,
    layout,
    now,
    old,
    progress,
    disabled,
    onBusy,
    onFreed,
  }: {
    banc: Commands;
    project: string;
    layout: Layout;
    now: number;
    /** Not opened here for a long time: its space is offered, never taken. */
    old: boolean;
    progress: SyncProgress | null;
    disabled: boolean;
    onBusy: (busy: boolean) => void;
    onFreed: () => Promise<void>;
  } = $props();

  let plan = $state<FreePlan | null>(null);
  let working = $state<'look' | 'free' | null>(null);
  let freed = $state<Freed | null>(null);
  let error = $state('');
  /** Resolve needs the proxies and the media: they are left out at first. */
  let chosen = $state<Record<FileClass, boolean>>(choices());

  const files = $derived((plan?.files ?? []).filter((file) => chosen[classOf(layout, file.path)]));

  function choices(): Record<FileClass, boolean> {
    return { original: true, export: true, proxy: false, media: false };
  }

  async function run(what: 'look' | 'free', work: () => Promise<void>) {
    working = what;
    error = '';
    onBusy(true);
    try {
      await work();
    } catch (e) {
      error = errorMessage(e);
    }
    working = null;
    onBusy(false);
  }

  const look = () =>
    run('look', async () => {
      plan = null;
      freed = null;
      chosen = choices();
      plan = await banc.lookToFree(project);
    });

  const free = () =>
    run('free', async () => {
      // Exactly the list on the screen. The agent checks each file again.
      const shown = files;
      plan = null;
      freed = await banc.freeFiles(project, shown);
      await onFreed();
    });
</script>

{#snippet list(all: { path: string; size: number }[])}
  <ul class="names">
    {#each all as file (file.path)}
      <li>{t('free.file', { path: file.path, size: fileSize(file.size) })}</li>
    {/each}
  </ul>
{/snippet}

{#snippet stays(kept: KeptFile[])}
  {#each keptGroups(kept) as group (group.id)}
    <details>
      <summary>{t(group.key, group.values)}</summary>
      {@render list(group.files)}
    </details>
  {/each}
{/snippet}

<div class="stack" aria-live="polite">
  {#if old && plan === null}<p>{t('free.old')}</p>{/if}
  {#if plan === null || working}
    <button class="link" onclick={look} disabled={disabled || working !== null}>
      {t('free.action')}
    </button>
  {/if}
  {#if working}
    <p>
      {t(working === 'look' ? 'free.looking' : 'free.working')}
      {#if progress}{t('projects.progress', { ...progress })}{/if}
    </p>
  {/if}
  {#if error}<p role="alert">{error}</p>{/if}
  {#if plan && working === null}
    <div class="note">
      <h3>{t('free.action')}</h3>
      <p class="muted">{t('free.opened', { when: dayText(plan.opened_at, now) })}</p>
      <table>
        <tbody>
          {#each plan.usage as usage (usage.class)}
            {@const free = plan.files.filter((file) => classOf(layout, file.path) === usage.class)}
            {#if usage.team_files > 0 || usage.here_files > 0}
              <tr>
                <td><strong>{t(`free.class.${usage.class}`)}</strong></td>
                <td class="muted">
                  {t('free.usage', {
                    here: fileSize(usage.here_bytes),
                    total: fileSize(usage.team_bytes),
                  })}
                </td>
                <td>
                  {#if free.length > 0}
                    <label class="check">
                      <input type="checkbox" bind:checked={chosen[usage.class]} />
                      {t('free.choose', { files: free.length, size: fileSize(totalSize(free)) })}
                    </label>
                  {:else}
                    <span class="muted">{t('free.none_of_class')}</span>
                  {/if}
                </td>
              </tr>
            {/if}
          {/each}
        </tbody>
      </table>
      {#if files.length > 0}
        <p>{t('free.explain')}</p>
        {#if chosen.proxy || chosen.media}<p class="warn">{t('free.offline')}</p>{/if}
        <details>
          <summary>{t('free.list', { files: files.length })}</summary>
          {@render list(files)}
        </details>
      {:else if plan.files.length === 0}
        <p>{t('free.nothing')}</p>
      {/if}
      {@render stays(plan.kept)}
      <div class="actions">
        {#if files.length > 0}
          <button class="danger" onclick={free} {disabled}>
            {t('free.confirm', { size: fileSize(totalSize(files)) })}
          </button>
        {/if}
        <button class="link" onclick={() => (plan = null)}>{t('free.cancel')}</button>
      </div>
    </div>
  {/if}
  {#if freed && working === null}
    <p class="ok">{t('free.done', { files: freed.files, size: fileSize(freed.bytes) })}</p>
    {@render stays(freed.kept)}
  {/if}
</div>

<style>
  .note {
    width: 100%;
  }
  summary {
    font-weight: 400;
  }
</style>
