<!-- The NAS: what it holds, its folders and its files. The address says which. -->
<script lang="ts">
  import { onMount } from 'svelte';

  import { api, type Depot } from '../lib/api';
  import { chosen, memory } from '../lib/depot';
  import { t } from '../lib/i18n';
  import { hrefOf, type NasRoute } from '../lib/routes';
  import { again } from './again.svelte';
  import Head from './Head.svelte';
  import NasFile from './NasFile.svelte';
  import NasFolder from './NasFolder.svelte';
  import NasSpace from './NasSpace.svelte';
  import type { Team } from './team.svelte';

  let { team, route }: { team: Team; route: NasRoute } = $props();

  let depots = $state<Depot[] | null>(null);
  const depot = $derived(depots && chosen(depots, route));
  const away = $derived(depot && memory(depot, team.now));
  const isFile = $derived(route.file !== undefined || route.version !== undefined);
  const isList = $derived(
    route.project !== undefined || route.search !== undefined || route.absent === true,
  );
  const href = $derived(hrefOf(route));

  async function read() {
    await team.attempt(async () => {
      depots = await api.depots();
    });
  }

  onMount(read);
  again(() => team.now, read);
</script>

{#if depots === null}
  <Head title={t('nav.nas')} />
  {#if !team.error}<p class="muted" aria-live="polite">{t('common.loading')}</p>{/if}
{:else if depots.length === 0}
  <Head title={t('nas.none')} intro={t('nas.none_help')} />
  <a class="button primary" href={hrefOf({ page: 'invite_nas' })}>{t('home.invite_nas')}</a>
{:else if !depot}
  <Head title={t('common.gone')} />
  <p>{t('error.depot_unknown')}</p>
  <p class="quiet"><a href={hrefOf({ page: 'nas' })}>{t('nav.nas')}</a></p>
{:else}
  {#if away}
    <div class="note" role="status">
      <div>
        <strong class="warn">{t('nas.offline')}</strong>
        <p>{away}</p>
      </div>
    </div>
  {/if}
  {#if isFile}
    {#key href}<NasFile {team} {depot} {route} />{/key}
  {:else if isList}
    {#key href}<NasFolder {team} {depot} {route} />{/key}
  {:else}
    {#key depot.id}<NasSpace {team} {depot} {depots} {route} />{/key}
  {/if}
{/if}

<style>
  .note {
    margin-bottom: 22px;
  }
</style>
