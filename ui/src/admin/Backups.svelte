<script lang="ts">
  import { onDestroy } from 'svelte';

  import { api, type BackupStatus } from '../lib/api';
  import { relativeTime } from '../lib/format';
  import { t } from '../lib/i18n';

  let {
    status,
    now,
    attempt,
    onChanged,
  }: {
    status: BackupStatus;
    now: number;
    attempt: (action: () => Promise<void>) => Promise<boolean>;
    onChanged: (status: BackupStatus) => void;
  } = $props();

  const dates = new Intl.DateTimeFormat('fr-FR', { dateStyle: 'long', timeStyle: 'short' });
  const date = (seconds: number) => dates.format(new Date(seconds * 1000));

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

  /** Until the depot has it, or nobody can say any more. */
  async function follow() {
    const ok = await attempt(async () => onChanged(await api.backups()));
    if (ok && status.busy && !left) {
      timer = setTimeout(follow, 3000);
    }
  }

  async function backUp() {
    clearTimeout(timer);
    if (await attempt(async () => onChanged(await api.backUp()))) {
      timer = setTimeout(follow, 1500);
    }
  }
</script>

<section>
  <h2>{t('backup.title')}</h2>
  <p>{t('backup.intro')}</p>

  {#if status.alert}
    <p class="banner" class:warn={status.alert === 'never'}>{t(`backup.alert.${status.alert}`)}</p>
  {/if}
  {#each refusals as depot (depot.name)}
    <p class="banner">
      {t('backup.refused', {
        depot: depot.name,
        reason: t(`backup.refusal.${depot.refusal}`),
      })}
    </p>
  {/each}
  {#if status.failed_at !== null}
    <p class="banner">{t('backup.failed', { date: date(status.failed_at) })}</p>
  {/if}

  {#if status.last_good}
    <p>
      {t('backup.last_good')}
      <strong>{date(status.last_good.made_at)}</strong>
      ({relativeTime(status.last_good.made_at, now)})
    </p>
    {#if status.last_good.library.state === 'included'}
      <p>
        {t('backup.library_included', { date: date(status.last_good.library.made_at) })}
      </p>
    {:else if status.last_good.library.state === 'missing'}
      <p class="banner">{t('backup.library_missing')}</p>
    {/if}
  {/if}

  <p>
    <button onclick={backUp} disabled={status.busy || status.depots.length === 0}>
      {t('backup.now')}
    </button>
    <span class="muted" aria-live="polite">{status.busy ? t('backup.busy') : ''}</span>
  </p>
  <p class="muted">{t('backup.restore')}</p>
</section>

{#if status.keys.length > 0}
  <section>
    <h2>{t('backup.keys')}</h2>
    <p>{t('backup.keys_help')}</p>
    <ul>
      {#each status.keys as key (key.fingerprint)}
        <li>
          <code translate="no">{key.fingerprint}</code>
          {t(key.current ? 'backup.key_current' : 'backup.key_old', {
            date: date(key.last_made_at),
          })}
        </li>
      {/each}
    </ul>
    {#if oldKeys.length > 0}<p>{t('backup.keys_changed')}</p>{/if}
  </section>
{/if}

<section>
  <h2>{t('checks.title')}</h2>
  <p>{t('checks.intro')}</p>
  {#if status.checks.files === 0}
    <p class="empty">{t('checks.none')}</p>
  {:else}
    <p>
      {t('checks.files', { count: status.checks.files })}
      {#if status.checks.oldest !== null}
        {t('checks.oldest', { date: date(status.checks.oldest) })}
      {/if}
      {#if status.checks.never > 0}{t('checks.never', { count: status.checks.never })}{/if}
    </p>
  {/if}
  {#if status.damaged.length > 0}
    <p class="banner" class:warn={alone.length === 0}>
      {t(alone.length > 0 ? 'checks.lost' : 'checks.repairing')}
    </p>
    <div class="scroll">
      <table>
        <thead>
          <tr>
            <th>{t('checks.file')}</th>
            <th>{t('checks.depot')}</th>
            <th>{t('checks.found')}</th>
            <th>{t('checks.state')}</th>
          </tr>
        </thead>
        <tbody>
          {#each status.damaged as file, index (index)}
            <tr>
              <td>
                {file.path ?? t('checks.unknown_file')}
                {#if file.project}<br /><small>{file.project}</small>{/if}
              </td>
              <td>{file.depot}</td>
              <td>{date(file.found_at)}</td>
              <td>
                <span class="pill {file.elsewhere ? 'warn' : 'bad'}">
                  {t(file.elsewhere ? 'checks.elsewhere' : 'checks.alone')}
                </span>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</section>
