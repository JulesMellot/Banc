<!-- The versions of the edit: kept by Banc, taken up again in a new project. -->
<script lang="ts">
  import { untrack } from 'svelte';

  import { versionOutcome } from '../lib/agent';
  import type { Commands, Version, VersionAnswer, VersionOutcome } from '../lib/agent';
  import { errorMessage } from '../lib/format';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import { whenText } from '../lib/when';

  let {
    banc,
    project,
    now,
    disabled,
    shown,
    archived = false,
  }: {
    banc: Commands;
    project: string;
    now: number;
    disabled: boolean;
    shown: boolean;
    /** Nothing new enters the project. */
    archived?: boolean;
  } = $props();

  let versions = $state<Version[]>([]);
  let more = $state(false);
  /** What is not among the versions yet. */
  let left = $state<'waiting' | 'due' | null>(null);
  let working = $state<'list' | 'publish' | 'restore' | null>(null);
  let outcome = $state<VersionOutcome | null>(null);
  let comment = $state('');
  let error = $state('');

  const message = $derived(outcome === null ? null : versionOutcome(outcome));
  const succeeded = $derived(
    outcome !== null && ['published', 'unchanged', 'restored'].includes(outcome.state),
  );

  async function work(what: 'list' | 'publish' | 'restore', does: () => Promise<void>) {
    working = what;
    error = '';
    try {
      await does();
    } catch (e) {
      error = errorMessage(e);
    }
    working = null;
  }

  function take(answer: VersionAnswer, older: boolean) {
    if (answer.state !== 'listed') {
      outcome = answer;
      return;
    }
    versions = older ? [...versions, ...answer.versions] : answer.versions;
    more = answer.more;
    left = answer.waiting > 0 ? 'waiting' : answer.due ? 'due' : null;
  }

  const refresh = async () => take(await banc.versions(project, null), false);

  $effect(() => {
    if (shown) {
      untrack(() => {
        if (working === null) {
          void work('list', refresh);
        }
      });
    }
  });

  const older = () =>
    work('list', async () => {
      const last = versions.at(-1);
      take(await banc.versions(project, last?.number ?? null), true);
    });

  function publish(event: SubmitEvent) {
    event.preventDefault();
    outcome = null;
    void work('publish', async () => {
      outcome = await banc.publishVersion(project, comment.trim());
      if (outcome.state !== 'blocked') {
        comment = '';
      }
      await refresh();
    });
  }

  function restore(version: Version) {
    outcome = null;
    void work('restore', async () => {
      outcome = await banc.restoreVersion(project, version.number);
    });
  }
</script>

<div class="news" aria-live="polite">
  {#if working && (working !== 'list' || versions.length === 0)}
    <p class="muted">{t(`versions.working.${working}`)}</p>
  {/if}
  {#if error}<p role="alert">{error}</p>{/if}
  {#if message}
    <p class={{ ok: succeeded }} role={succeeded ? undefined : 'alert'}>
      {t(message.key, message.values)}
    </p>
  {/if}
  {#if left}<p class="muted">{t(`versions.left.${left}`)}</p>{/if}
  {#if versions.length === 0 && working === null && !error && outcome?.state !== 'blocked'}
    <p class="muted">{t('versions.empty')}</p>
  {/if}
</div>
<div class="versions">
  {#if versions.length > 0}
    <table>
      <tbody>
        {#each versions as version (version.number)}
          <tr>
            <td>
              <strong>
                {t('versions.number', { number: version.number })}
              </strong>{#if version.comment}, {version.comment}{/if}
            </td>
            <td class="muted" title={t('history.by_title', { machine: version.machine })}>
              {t('versions.by', {
                user: version.user,
                when: whenText(version.published_at, now),
              })}
            </td>
            <td class="n muted">{fileSize(version.size)}</td>
            <td class="n">
              <button
                class="link"
                onclick={() => restore(version)}
                disabled={disabled || working !== null}
              >
                {t('versions.restore')}
              </button>
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
    {#if more}
      <button class="link" onclick={older} disabled={working !== null}>
        {t('versions.older')}
      </button>
    {/if}
    <p class="muted">{t('versions.restore_hint')}</p>
  {/if}
  {#if !archived}
    <form onsubmit={publish}>
      <label>
        {t('versions.comment')}
        <input bind:value={comment} maxlength="500" autocomplete="off" />
      </label>
      <button
        type="submit"
        disabled={disabled || working !== null}
        aria-busy={working === 'publish'}
      >
        {t('versions.publish')}
      </button>
    </form>
    <p class="muted">{t('versions.intro')}</p>
  {/if}
</div>

<style>
  .versions {
    display: grid;
    gap: 14px;
    justify-items: start;
  }
  .news p {
    margin-bottom: 12px;
  }
  p {
    max-width: 70ch;
  }
  form {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: 10px;
    max-width: none;
    margin-top: 10px;
  }
  label {
    width: 280px;
  }
  form button {
    min-height: 38px;
  }
</style>
