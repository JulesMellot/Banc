<!-- The backups of the server on the NAS, and the check of the files it holds. -->
<script lang="ts">
  import { onDestroy } from 'svelte';

  import Fold from '../app/Fold.svelte';
  import { api } from '../lib/api';
  import { t } from '../lib/i18n';
  import { hrefOf } from '../lib/routes';
  import { dayText, whenText } from '../lib/when';
  import Head from './Head.svelte';
  import type { Team } from './team.svelte';

  let { team }: { team: Team } = $props();

  const when = (at: number) => whenText(at, team.now);
  const status = $derived(team.backups!);
  const refusals = $derived(
    status.depots.flatMap(({ name, refusal }) => (refusal ? [{ name, refusal }] : [])),
  );
  const oldKeys = $derived(status.keys.filter((key) => !key.current));
  const alone = $derived(status.damaged.filter((file) => !file.elsewhere));

  let timer: ReturnType<typeof setTimeout> | undefined;
  let left = false;
  onDestroy(() => {
    left = true;
    clearTimeout(timer);
  });

  /** Until the NAS has it, or nobody can say any more. */
  async function follow() {
    const done = await team.attempt(async () => {
      team.backups = await api.backups();
    });
    if (done && status.busy && !left) {
      timer = setTimeout(follow, 3000);
    }
  }

  async function backUp() {
    clearTimeout(timer);
    const asked = await team.attempt(async () => {
      team.backups = await api.backUp();
    });
    if (asked && !left) {
      timer = setTimeout(follow, 1500);
    }
  }
</script>

<Head
  title={t('nav.backups')}
  intro={t('backup.intro')}
  back={{ page: 'settings', text: t('nav.settings') }}
/>

<div class="stack">
  {#if status.alert}
    <p class={status.alert === 'never' ? 'warn' : 'bad'}>
      {t(`backup.alert.${status.alert}`)}
      {#if status.alert === 'no_depot'}
        <a href={hrefOf({ page: 'invite_nas' })}>{t('home.invite_nas')}</a>
      {/if}
    </p>
  {/if}
  {#each refusals as { name, refusal } (name)}
    <p class="bad">
      {t('backup.refused', { depot: name, reason: t(`backup.refusal.${refusal}`) })}
    </p>
  {/each}
  {#if status.failed_at !== null}
    <p class="bad">
      {t('backup.failed', { when: when(status.failed_at) })}
      <a href={hrefOf({ page: 'journal' })}>{t('backup.see_journal')}</a>
    </p>
  {/if}

  {#if status.last_good}
    {const { made_at, library } = $derived(status.last_good)}
    <p>
      <strong>{t('backup.last_good', { when: when(made_at) })}</strong>
      {#if library.state === 'included'}
        {t('backup.library_included', { when: when(library.made_at) })}
      {/if}
    </p>
    {#if library.state === 'missing'}<p class="bad">{t('backup.library_missing')}</p>{/if}
  {/if}
  <button
    onclick={backUp}
    disabled={status.busy || status.depots.length === 0}
    aria-busy={status.busy}
  >
    {t(status.busy ? 'backup.busy' : 'backup.now')}
  </button>
</div>

<h2 class="part">{t('checks.title')}</h2>
<div class="stack">
  <p class="muted">{t('checks.intro')}</p>
  {#if status.checks.files === 0}
    <p>{t('checks.none')}</p>
  {:else}
    <p>
      {t('checks.files', { n: status.checks.files })}
      {#if status.checks.oldest !== null}
        {t('checks.oldest', { day: dayText(status.checks.oldest, team.now) })}
      {/if}
      {#if status.checks.never > 0}{t('checks.never', { n: status.checks.never })}{/if}
    </p>
  {/if}
  {#if status.damaged.length > 0}
    <p class={alone.length > 0 ? 'bad' : 'warn'}>
      {t(alone.length > 0 ? 'checks.lost' : 'checks.repairing')}
    </p>
    <table class="lines">
      <thead>
        <tr>
          <th>{t('checks.file')}</th>
          <th>{t('checks.state')}</th>
          <th class="n">{t('checks.found')}</th>
        </tr>
      </thead>
      <tbody>
        {#each status.damaged as file, index (index)}
          <tr>
            <td>
              <strong>{file.path ?? t('checks.unknown_file')}</strong>
              {#if file.project}<br /><small>{file.project}</small>{/if}
            </td>
            <td>
              <span class={file.elsewhere ? 'warn' : 'bad'}>
                {t(file.elsewhere ? 'checks.elsewhere' : 'checks.alone')}
              </span>
            </td>
            <td class="n muted">{when(file.found_at)}<br /><small>{file.depot}</small></td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}
</div>

<div class="folds">
  {#if status.keys.length > 0}
    <Fold title={t('backup.keys')}>
      <div class="stack">
        <p>{t('backup.keys_help')}</p>
        <ul class="plain">
          {#each status.keys as key (key.fingerprint)}
            <li>
              <code translate="no">{key.fingerprint}</code><br />
              <small>
                {t(key.current ? 'backup.key_current' : 'backup.key_old', {
                  when: when(key.last_made_at),
                })}
              </small>
            </li>
          {/each}
        </ul>
      </div>
    </Fold>
  {/if}
  <Fold title={t('backup.restore_title')}><p class="wide">{t('backup.restore')}</p></Fold>
</div>
{#if oldKeys.length > 0}<p class="warn wide">{t('backup.keys_changed')}</p>{/if}

<style>
  .folds {
    margin: 28px 0 14px;
  }
  li {
    padding: 5px 0;
  }
</style>
