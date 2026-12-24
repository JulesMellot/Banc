<script lang="ts">
  import { onMount } from 'svelte';

  import { api, WEBHOOK_SERVICES, type Webhook, type WebhookService } from '../lib/api';
  import { relativeTime } from '../lib/format';
  import { hasMessage, t } from '../lib/i18n';

  let {
    now,
    attempt,
  }: { now: number; attempt: (action: () => Promise<void>) => Promise<boolean> } = $props();

  // `undefined`: on its way. `null`: turned off.
  let webhook = $state<Webhook | null | undefined>(undefined);
  let service = $state<WebhookService>('discord');
  let url = $state('');
  let names = $state(false);
  let busy = $state(false);
  let done = $state('');

  /** The address already kept can serve again, for its own service only. */
  const isKept = $derived(webhook?.service === service);
  const target = $derived({ service, ...(url.trim() === '' ? {} : { url: url.trim() }) });

  function show(status: Webhook | null) {
    webhook = status;
    if (status) {
      ({ service, names } = status);
    }
    // Never shown again once it is kept.
    url = '';
  }

  async function act(action: () => Promise<void>) {
    busy = true;
    done = '';
    await attempt(action);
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
      names = false;
      done = t('webhook.turned_off');
    });

  function failure(code: string): string {
    const key = `error.webhook_${code}`;
    return hasMessage(key) ? t(key) : t('error.unknown');
  }

  onMount(() => act(async () => show(await api.webhook())));
</script>

<section>
  <h2>{t('webhook.title')}</h2>
  <p>{t('webhook.intro')}</p>

  {#if webhook !== undefined}
    {#if webhook}
      <p>
        <span class="pill ok">{t('webhook.on')}</span>
        {t(`webhook.service.${webhook.service}`)} (<span translate="no">{webhook.host}</span>).
        {t(webhook.names ? 'webhook.with_names' : 'webhook.without_names')}
        {#if webhook.sent_at !== null}
          {t('webhook.sent', { when: relativeTime(webhook.sent_at, now) })}
        {/if}
      </p>
      {#if webhook.failed_at !== null && webhook.failure}
        <p class="banner">
          {t('webhook.failed', { when: relativeTime(webhook.failed_at, now) })}
          {failure(webhook.failure)}
        </p>
      {/if}
    {:else}
      <p>{t('webhook.off')}</p>
    {/if}

    <form onsubmit={save}>
      <label>
        {t('webhook.service')}
        <select bind:value={service}>
          {#each WEBHOOK_SERVICES as known (known)}
            <option value={known}>{t(`webhook.service.${known}`)}</option>
          {/each}
        </select>
      </label>
      <label class="address">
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
      <p class="muted">{t(`webhook.help.${service}`)}</p>

      <div class="leaves">
        <p><strong>{t('webhook.leaves')}</strong> {t('webhook.leaves_little')}</p>
        <label class="choice">
          <input type="checkbox" bind:checked={names} />
          {t('webhook.names')}
        </label>
        <p>{t('webhook.names_help')}</p>
      </div>

      <div class="actions">
        <button type="submit" disabled={busy}>
          {t(webhook ? 'webhook.save' : 'webhook.turn_on')}
        </button>
        <button
          type="button"
          class="ghost"
          disabled={busy || (!isKept && url.trim() === '')}
          onclick={test}
        >
          {t('webhook.test')}
        </button>
        {#if webhook}
          <button type="button" class="ghost" disabled={busy} onclick={turnOff}>
            {t('webhook.turn_off')}
          </button>
        {/if}
        <span class="muted" aria-live="polite">{done}</span>
      </div>
    </form>
  {/if}
</section>

<section>
  <h2>{t('webhook.stations_title')}</h2>
  <p>{t('webhook.stations')}</p>
</section>

<style>
  .address {
    flex: 1 1 22rem;
  }
  form > p,
  .leaves,
  .actions {
    flex: 1 0 100%;
  }
  .leaves {
    padding: 0.2rem 0.9rem;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
  }
  .choice {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.6rem;
  }
</style>
