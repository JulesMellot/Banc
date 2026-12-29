<!--
  One file: whether the NAS has it, who else does, and its revisions. An export
  can be shared from here, with the links of its project.
-->
<script lang="ts">
  import { onMount } from 'svelte';

  import Row from '../app/Row.svelte';
  import { api, HISTORY_PAGE, type Depot, type DepotDetail, type FileRevision } from '../lib/api';
  import { fileQuery, onlyCopy, split, stateSays } from '../lib/depot';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import type { NasRoute } from '../lib/routes';
  import { whenText } from '../lib/when';
  import { again } from './again.svelte';
  import Head from './Head.svelte';
  import Links from './Links.svelte';
  import NasPath from './NasPath.svelte';
  import type { Team } from './team.svelte';

  let { team, depot, route }: { team: Team; depot: Depot; route: NasRoute } = $props();

  let detail = $state.raw<DepotDetail | null>(null);
  let revisions = $state.raw<FileRevision[]>([]);
  let older = $state(false);
  let busy = $state(false);
  let links = $state(false);
  let sharing = $state<string | null>(null);

  /** Only an export that the project still shows. */
  const shared = $derived(detail?.use === 'export' && !detail.retired ? detail.path : null);

  const place = $derived(split(route.file ?? ''));
  const title = $derived(
    route.file === undefined ? t('safety.version', { number: route.version ?? 0 }) : place.name,
  );
  const says = $derived(detail && stateSays(detail.state, depot, team.now));

  const only = $derived(detail && onlyCopy(detail, depot));

  async function read() {
    await team.attempt(async () => {
      detail = await api.depotFile(depot.id, fileQuery(route));
    });
  }

  async function history(before: number | null = null) {
    busy = true;
    await team.attempt(async () => {
      const page = await api.fileHistory(route.project ?? 0, route.file ?? '', before);
      revisions = before === null ? page : [...revisions, ...page];
      older = page.length === HISTORY_PAGE;
    });
    busy = false;
  }

  onMount(async () => {
    await read();
    if (detail && route.file !== undefined) {
      await history();
    }
  });
  again(() => team.now, read);

  const by = (user: string, at: number) =>
    user
      ? t('history.by', { user, when: whenText(at, team.now) })
      : t('history.by_unknown', { when: whenText(at, team.now) });
</script>

<NasPath
  {depot}
  {route}
  project={detail?.project ?? null}
  folder={place.folder}
  versions={route.file === undefined}
/>
<Head {title} />

{#if !detail || !says}
  {#if !team.error}<p class="muted" aria-live="polite">{t('common.loading')}</p>{/if}
{:else}
  <Row title={t('nas.state')}>
    <span class={says.tone}>{says.text}</span>
    {#if only}<span class={only.tone}>{only.text}</span>{/if}
    {#if detail.damaged && detail.state !== 'damaged'}
      <span class="warn">{t('nas.says.replaced')}</span>
    {/if}
    {#if detail.holders.some((holder) => holder.id === depot.id)}
      <small>
        {detail.checked_at === null
          ? t('nas.no_check')
          : t('nas.last_check', { when: whenText(detail.checked_at, team.now) })}
      </small>
    {/if}
    {#if detail.retired}<small>{t('nas.retired')}</small>{/if}
  </Row>
  <Row title={t('nas.holders')}>
    {#each detail.holders as holder (holder.id)}
      <span>
        {holder.name}
        <small>
          {holder.connected
            ? t('safety.seen_online')
            : holder.last_seen_at === null
              ? t('safety.never_seen')
              : t('safety.seen', {
                  when: whenText(holder.last_seen_at, team.now),
                })}{#if !holder.counts}, <span class="warn">{t('nas.not_counted')}</span>{/if}
        </small>
      </span>
    {:else}
      <span class="bad">{t('safety.nobody')}</span>
    {/each}
  </Row>
  <Row title={t('nas.kind')}>{t(`nas.kind.${detail.use}`)}</Row>
  <Row title={t('media.size')}>{fileSize(detail.size)}</Row>
  <Row title={t('nas.sent')}>
    {by(detail.user, detail.changed_at)}
    {#if detail.machine}<small>{t('history.by_title', { machine: detail.machine })}</small>{/if}
  </Row>
  {#if detail.timeline}<Row title={t('nas.timeline')}>{detail.timeline}</Row>{/if}
  {#if detail.comment}<Row title={t('nas.comment')}>{detail.comment}</Row>{/if}
  {#if shared && links}
    <h2 class="part">{t('projects.tab.links')}</h2>
    <Links {team} project={detail.project.id} bind:sharing />
  {:else if shared}
    <p class="quiet">
      <button class="link" onclick={() => ((sharing = shared), (links = true))}>
        {t('links.share')}
      </button>
    </p>
  {/if}

  {#if revisions.length > 1}
    <h2 class="part">{t('nas.file_history')}</h2>
    <table class="lines">
      <tbody>
        {#each revisions as one (one.revision)}
          <tr>
            <td><strong>{t('history.revision', { revision: one.revision })}</strong></td>
            <td class="muted">
              {by(one.user, one.published_at)}
              {#if one.restored_from !== null}
                <br />{t('history.restored_from', { revision: one.restored_from })}
              {/if}
              {#if one.copies === 0}
                <br /><span class="warn">{t('history.no_copy')}</span>
              {:else if !one.at_depot}
                <br /><span class="warn">{t('history.not_at_depot')}</span>
              {/if}
            </td>
            <td class="n muted">{fileSize(one.size)}</td>
          </tr>
        {/each}
      </tbody>
    </table>
    {#if older}
      <p class="quiet">
        <button
          class="link"
          disabled={busy}
          onclick={() => history(revisions.at(-1)?.revision ?? null)}
        >
          {t('history.older')}
        </button>
      </p>
    {/if}
  {/if}
{/if}
