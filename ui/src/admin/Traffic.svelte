<script lang="ts">
  // How the files travelled, month by month.
  import type { TrafficMonth } from '../lib/api';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import { share } from '../lib/overview';

  let { months }: { months: TrafficMonth[] } = $props();

  const SHOWN = 12;
  const WAYS = ['direct', 'cached', 'relayed'] as const;
  const names = new Intl.DateTimeFormat('fr-FR', {
    month: 'long',
    year: 'numeric',
    timeZone: 'UTC',
  });
  const name = (month: number) =>
    names.format(new Date(Date.UTC(Math.floor(month / 100), (month % 100) - 1, 1)));
</script>

<section>
  <h2>{t('traffic.title')}</h2>
  {#if months.length === 0}
    <p class="empty">{t('traffic.none')}</p>
  {:else}
    <p class="muted">{t('traffic.help')}</p>
    <ul>
      {#each months.slice(0, SHOWN) as month (month.month)}
        {@const total = month.direct + month.relayed + month.cached}
        <li>
          <span class="line">
            <strong>{name(month.month)}</strong>
            <small>{t('traffic.received', { size: fileSize(total) })}</small>
          </span>
          <span class="bar" aria-hidden="true">
            {#each WAYS as way (way)}
              {#if month[way] > 0}
                <span class={way} style:flex-grow={month[way] / total}></span>
              {/if}
            {/each}
          </span>
          <span class="line">
            <small class="ways">
              {#each WAYS as way (way)}
                <span><i class={way}></i>{t(`traffic.${way}`)} {share(month[way], total)}</span>
              {/each}
            </small>
            <small>{t('traffic.outbound', { size: fileSize(month.outbound) })}</small>
          </span>
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  li {
    display: grid;
    gap: 0.3rem;
    padding: 0.6rem 0;
    border-top: 1px solid var(--border);
  }
  li:first-child {
    border-top: none;
  }
  .line {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: 0.1rem 1rem;
  }
  .ways {
    display: flex;
    flex-wrap: wrap;
    gap: 0.1rem 0.9rem;
  }
  .bar {
    display: flex;
    gap: 2px;
    height: 8px;
    border-radius: 999px;
    overflow: hidden;
    background: var(--sunken);
  }
  .bar span {
    flex-basis: 0;
    min-width: 3px;
  }
  i {
    display: inline-block;
    width: 0.6rem;
    height: 0.6rem;
    margin-right: 0.3rem;
    border-radius: 2px;
  }
  .direct {
    background: var(--ok);
  }
  .cached {
    background: var(--focus);
  }
  .relayed {
    background: var(--warn);
  }
</style>
