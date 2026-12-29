<!-- What is set once: one line each, with where it stands. -->
<script lang="ts">
  import { onMount } from 'svelte';

  import Row from '../app/Row.svelte';
  import { api, type Admin, type SecondFactor, type Webhook } from '../lib/api';
  import { t } from '../lib/i18n';
  import { hrefOf, type PlainPage } from '../lib/routes';
  import { whenText } from '../lib/when';
  import Head from './Head.svelte';
  import type { Team } from './team.svelte';

  let { team, admin }: { team: Team; admin: Admin } = $props();

  // `undefined`: on its way, or the server could not say.
  let webhook = $state<Webhook | null | undefined>(undefined);
  let factor = $state<SecondFactor | undefined>(undefined);
  const good = $derived(team.backups?.last_good);

  onMount(() => {
    void team.attempt(async () => {
      [webhook, factor] = await Promise.all([api.webhook(), api.secondFactor()]);
    });
  });
</script>

{#snippet to(page: PlainPage, change: boolean)}
  <a href={hrefOf({ page })}>{t(change ? 'common.change' : 'common.open')}</a>
{/snippet}

<Head title={t('nav.settings')} />

{#if team.about}
  <Row title={t('settings.server')}>
    {t('nav.version', { version: team.about.version })}
    {#if team.about.built_at !== null}
      <span class="muted">
        {t('settings.server_built', { when: whenText(team.about.built_at, team.now) })}
      </span>
    {/if}
    {#if team.about.revision}
      <code translate="no">{team.about.revision.slice(0, 7)}</code>
    {/if}
  </Row>
{/if}
<Row title={t('nav.backups')}>
  {#if team.backups?.alert}
    <span class={team.backups.alert === 'never' ? 'warn' : 'bad'}>
      {t(`settings.backup_${team.backups.alert}`)}
    </span>
  {/if}
  {#if good}
    <span class="muted">
      {t('settings.backup_last', { when: whenText(good.made_at, team.now) })}
    </span>
  {/if}
  {#snippet action()}{@render to('backups', false)}{/snippet}
</Row>
<Row title={t('nav.notifications')}>
  <span class="muted">
    {#if webhook === null}
      {t('settings.webhook_off')}
    {:else if webhook}
      {t(`webhook.service.${webhook.service}`)}
    {/if}
  </span>
  {#if webhook?.failed_at != null}<span class="warn">{t('settings.webhook_failed')}</span>{/if}
  {#snippet action()}{@render to('notifications', true)}{/snippet}
</Row>
<Row title={t('nav.security')}>
  <span class="muted">
    {admin.name}{#if factor}, {t(
        factor.enabled ? 'settings.factor_on' : 'settings.factor_off',
      )}{/if}
  </span>
  {#snippet action()}{@render to('security', true)}{/snippet}
</Row>
<Row title={t('nav.journal')}>
  <span class="muted">{t('settings.journal')}</span>
  {#snippet action()}{@render to('journal', false)}{/snippet}
</Row>
<Row title={t('adminkey.title')}>
  {#if team.adminKey?.fingerprint}
    <span class="muted">{t('settings.key')}</span>
    <code translate="no">{team.adminKey.fingerprint}</code>
  {:else}
    <span class="bad">{t('settings.no_key')}</span>
  {/if}
</Row>
