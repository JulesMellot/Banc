<script lang="ts">
  import { LANGUAGES, languageName, type Language } from '../lib/language';
  import { onMount } from 'svelte';

  import { api, WEBHOOK_SERVICES, type Webhook, type WebhookService } from '../lib/api';
  import { hasMessage, t } from '../lib/i18n';
  import { whenText } from '../lib/when';
  import Head from './Head.svelte';
  import type { Team } from './team.svelte';

  let { team }: { team: Team } = $props();

  // `undefined`: on its way. `null`: turned off.
  let webhook = $state<Webhook | null | undefined>(undefined);
  let language = $state<Language>('fr');
  let service = $state<WebhookService>('discord');
  let url = $state('');
  let names = $state(false);
  let busy = $state(false);
  let done = $state('');

  /** The address already kept can serve again, for its own service only. */
  const isKept = $derived(webhook?.service === service);
  const target = $derived({ service, language, ...(url.trim() === '' ? {} : { url: url.trim() }) });

  function show(status: Webhook | null) {
    webhook = status;
    if (status) {
      ({ service, names } = status);
      language = status.language ?? 'fr';
    }
    // Never shown again once it is kept.
    url = '';
  }

  async function act(action: () => Promise<void>) {
    busy = true;
    done = '';
    await team.attempt(action);
    busy = false;
  }

  function save(event: SubmitEvent) {
    event.preventDefault();
    return act(async () => {
      show(await api.saveWebhook({ ...target, names }));
      done = t('webhook.saved');
    });
  }

  const test = () =>
    act(async () => {
      await api.testWebhook(target);
      done = t('webhook.tested');
    });

  const turnOff = () =>
    act(async () => {
      await api.turnWebhookOff();
      show(null);
      language = 'fr';
      names = false;
      done = t('webhook.turned_off');
    });

  function failure(code: string): string {
    const key = `error.webhook_${code}`;
    return hasMessage(key) ? t(key) : t('error.unknown');
  }

  onMount(() => act(async () => show(await api.webhook())));
</script>

<Head
  title={t('nav.notifications')}
  intro={t('webhook.intro')}
  back={{ page: 'settings', text: t('nav.settings') }}
/>

{#if webhook === undefined}
  {#if busy}<p class="muted" aria-live="polite">{t('common.loading')}</p>{/if}
{:else}
  <div class="stack standing">
    {#if webhook}
      <p>
        {t('webhook.on', { service: t(`webhook.service.${webhook.service}`) })}
        <span class="muted" translate="no">{webhook.host}</span>
        {#if webhook.sent_at !== null}
          <br />{t('webhook.sent', { when: whenText(webhook.sent_at, team.now) })}
        {/if}
      </p>
      {#if webhook.failed_at !== null && webhook.failure}
        <p class="bad">
          {t('webhook.failed', { when: whenText(webhook.failed_at, team.now) })}
          {failure(webhook.failure)}
        </p>
      {/if}
    {:else}
      <p>{t('webhook.off')}</p>
    {/if}
  </div>

  <form class="page" onsubmit={save}>
    <div class="fields">
      <label>
        {t('webhook.language')}
        <select bind:value={language}>
          {#each LANGUAGES as code (code)}<option lang={code} value={code}>
              {languageName(code)}
            </option>{/each}
        </select>
      </label>
      <label>
        {t('webhook.service')}
        <select bind:value={service}>
          {#each WEBHOOK_SERVICES as known (known)}
            <option value={known}>{t(`webhook.service.${known}`)}</option>
          {/each}
        </select>
      </label>
      <label>
        {t('webhook.address')}
        <input
          type="password"
          bind:value={url}
          required={!isKept}
          placeholder={isKept ? t('webhook.address_kept') : ''}
          autocomplete="off"
          maxlength="2048"
          spellcheck="false"
        />
      </label>
      <p class="muted whole wide">{t(`webhook.help.${service}`)}</p>
    </div>
    <div class="stack">
      <label class="check">
        <input type="checkbox" bind:checked={names} />
        <span>{t('webhook.names')}<br /><small>{t('webhook.names_help')}</small></span>
      </label>
      <p class="muted">{t('webhook.leaves')}</p>
    </div>
    <div class="actions">
      <button type="submit" class="primary" disabled={busy} aria-busy={busy}>
        {t(webhook ? 'common.save' : 'webhook.turn_on')}
      </button>
      <button type="button" disabled={busy || (!isKept && url.trim() === '')} onclick={test}>
        {t('webhook.test')}
      </button>
      {#if webhook}
        <button type="button" class="link" disabled={busy} onclick={turnOff}>
          {t('webhook.turn_off')}
        </button>
      {/if}
      <span class="muted" aria-live="polite">{done}</span>
    </div>
  </form>
{/if}

<h2 class="part">{t('webhook.stations_title')}</h2>
<p class="wide">{t('webhook.stations')}</p>

<style>
  .standing {
    margin-bottom: 22px;
  }
</style>
