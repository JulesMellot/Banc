<script lang="ts">
  import { versionOutcome } from '../lib/agent';
  import type { Commands, Version, VersionAnswer, VersionOutcome } from '../lib/agent';
  import { errorMessage, relativeTime } from '../lib/format';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';

  let {
    banc,
    project,
    now,
    disabled,
    archived = false,
  }: {
    banc: Commands;
    project: string;
    now: number;
    disabled: boolean;
    /** Nothing new enters the project. */
    archived?: boolean;
  } = $props();

  let shown = $state(false);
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

  function toggle() {
    shown = !shown;
    outcome = null;
    if (shown) {
      void work('list', refresh);
    }
  }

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

<button class="ghost" onclick={toggle} aria-expanded={shown} disabled={working !== null}>
  {t('versions.title')}
</button>
{#if shown}
  <div>
    <p><small>{t('versions.intro')}</small></p>
    {#if working}<p aria-live="polite">{t(`versions.working.${working}`)}</p>{/if}
    {#if error}<p role="alert">{error}</p>{/if}
    {#if message}
      <p role={succeeded ? 'status' : 'alert'}>{t(message.key, message.values)}</p>
    {/if}
    {#if left}<p>{t(`versions.left.${left}`)}</p>{/if}
    {#if !archived}<form onsubmit={publish}>
        <label>
          {t('versions.comment')}
          <input bind:value={comment} maxlength="500" autocomplete="off" />
        </label>
        <button type="submit" disabled={disabled || working !== null}>
          {t('versions.publish')}
        </button>
      </form>{/if}
    {#if versions.length === 0 && working === null && !error}<p>{t('versions.empty')}</p>{/if}
    <ul>
      {#each versions as version (version.number)}
        <li>
          <strong>{t('versions.number', { number: version.number })}</strong>
          <small>
            {t('versions.by', {
              user: version.user,
              machine: version.machine,
              when: relativeTime(version.published_at, now),
              size: fileSize(version.size),
            })}
          </small>
          {#if version.comment}<p>{version.comment}</p>{/if}
          <button
            class="ghost"
            onclick={() => restore(version)}
            disabled={disabled || working !== null}
          >
            {t('versions.restore')}
          </button>
        </li>
      {/each}
    </ul>
    {#if more}
      <button class="ghost" onclick={older} disabled={working !== null}>
        {t('versions.older')}
      </button>
    {/if}
  </div>
{/if}

<style>
  ul {
    list-style: none;
    padding: 0;
  }
  li {
    padding: 0.4rem 0;
  }
  p {
    margin: 0.4rem 0;
    overflow-wrap: anywhere;
  }
</style>
