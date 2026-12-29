<!-- How the files travelled, month by month, and what the server keeps. -->
<script lang="ts">
  import { locale } from '../lib/i18n/current.svelte';

  import Fold from '../app/Fold.svelte';
  import type { CacheSummary, TrafficMonth } from '../lib/api';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import { share } from '../lib/overview';

  let { months, cache }: { months: TrafficMonth[]; cache: CacheSummary | null } = $props();

  const SHOWN = 12;
  const WAYS = ['direct', 'cached', 'relayed'] as const;
  const names = $derived(
    new Intl.DateTimeFormat(locale(), {
      month: 'long',
      year: 'numeric',
      timeZone: 'UTC',
    }),
  );
  const name = (month: number) =>
    names.format(new Date(Date.UTC(Math.floor(month / 100), (month % 100) - 1, 1)));
</script>

<Fold title={t('traffic.title')}>
  <div class="stack">
    <p class="muted">{t('traffic.help')}</p>
    {#if months.length === 0}
      <p>{t('traffic.none')}</p>
    {:else}
      <div class="scroll">
        <table>
          <thead>
            <tr>
              <th>{t('traffic.month')}</th>
              <th class="n">{t('traffic.received')}</th>
              {#each WAYS as way (way)}<th class="n">{t(`traffic.${way}`)}</th>{/each}
              <th class="n">{t('traffic.outbound')}</th>
            </tr>
          </thead>
          <tbody>
            {#each months.slice(0, SHOWN) as month (month.month)}
              {const total = $derived(month.direct + month.relayed + month.cached)}
              <tr>
                <td>{name(month.month)}</td>
                <td class="n">{fileSize(total)}</td>
                {#each WAYS as way (way)}
                  <td class="n muted">{share(month[way], total)}</td>
                {/each}
                <td class="n muted">{fileSize(month.outbound)}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
    {#if cache}
      <p class="muted">
        {cache.quota > 0 || cache.files > 0
          ? t('cache.used', {
              used: fileSize(cache.used),
              quota: fileSize(cache.quota),
              n: cache.waiting,
            })
          : t('cache.off')}
      </p>
    {/if}
  </div>
</Fold>
