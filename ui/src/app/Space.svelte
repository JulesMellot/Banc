<script lang="ts">
  import {
    classOf,
    keptGroups,
    totalSize,
    type Commands,
    type FileClass,
    type Freed,
    type FreePlan,
    type KeptFile,
    type SyncProgress,
  } from '../lib/agent';
  import { errorMessage, relativeTime } from '../lib/format';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';

  let {
    banc,
    project,
    now,
    old,
    progress,
    disabled,
    onBusy,
    onFreed,
  }: {
    banc: Commands;
    project: string;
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

  const files = $derived((plan?.files ?? []).filter((file) => chosen[classOf(file.path)]));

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

{#snippet stays(kept: KeptFile[])}
  {#each keptGroups(kept) as group (group.id)}
    <details>
      <summary>{t(group.key, group.values)}</summary>
      <ul>
        {#each group.files as file (file.path)}
          <li>{t('free.file', { path: file.path, size: fileSize(file.size) })}</li>
        {/each}
      </ul>
    </details>
  {/each}
{/snippet}

{#if old}<p>{t('free.old')}</p>{/if}
<button class="ghost" onclick={look} disabled={disabled || working !== null}>
  {t('free.action')}
</button>
{#if working}
  <p aria-live="polite">
    {t(working === 'look' ? 'free.looking' : 'free.working')}
    {#if progress}{t('projects.progress', { ...progress })}{/if}
  </p>
{/if}
{#if error}<p role="alert">{error}</p>{/if}
{#if plan && working === null}
  <p>{t('free.opened', { when: relativeTime(plan.opened_at, now) })}</p>
  <ul>
    {#each plan.usage as usage (usage.class)}
      {@const free = plan.files.filter((file) => classOf(file.path) === usage.class)}
      {#if usage.team_files > 0 || usage.here_files > 0}
        <li>
          {t('free.usage', {
            name: t(`free.class.${usage.class}`),
            here: fileSize(usage.here_bytes),
            total: fileSize(usage.team_bytes),
          })}
          {#if free.length > 0}
            <label>
              <input type="checkbox" bind:checked={chosen[usage.class]} />
              {t('free.choose', { files: free.length, size: fileSize(totalSize(free)) })}
            </label>
          {/if}
        </li>
      {/if}
    {/each}
  </ul>
  {#if files.length > 0}
    <p>{t('free.explain')}</p>
    {#if chosen.proxy || chosen.media}<p>{t('free.offline')}</p>{/if}
    <details>
      <summary>{t('free.list', { files: files.length })}</summary>
      <ul>
        {#each files as file (file.path)}
          <li>{t('free.file', { path: file.path, size: fileSize(file.size) })}</li>
        {/each}
      </ul>
    </details>
    <button onclick={free} {disabled}>
      {t('free.confirm', { files: files.length, size: fileSize(totalSize(files)) })}
    </button>
    <button class="ghost" onclick={() => (plan = null)}>{t('free.cancel')}</button>
  {:else if plan.files.length === 0}
    <p role="status">{t('free.nothing')}</p>
  {/if}
  {@render stays(plan.kept)}
{/if}
{#if freed && working === null}
  <p role="status">
    {t('free.done', { files: freed.files, size: fileSize(freed.bytes) })}
  </p>
  {@render stays(freed.kept)}
{/if}

<style>
  p,
  ul {
    margin: 0.4rem 0;
    overflow-wrap: anywhere;
  }
  details ul {
    max-height: 16rem;
    overflow-y: auto;
  }
</style>
