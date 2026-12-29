<!-- A folder of the NAS, the files that a search finds, or those that are absent. -->
<script lang="ts">
  import { onMount, untrack } from 'svelte';

  import type { Depot, DepotEntry } from '../lib/api';
  import {
    isFlat,
    lack,
    nearExports,
    orderOf,
    sorted,
    split,
    stateLine,
    type Line,
  } from '../lib/depot';
  import { foldersOf } from '../lib/folders';
  import { t } from '../lib/i18n';
  import { fileSize } from '../lib/manifest';
  import { hrefOf, type NasRoute, type Sort } from '../lib/routes';
  import { whenText } from '../lib/when';
  import { again } from './again.svelte';
  import Head from './Head.svelte';
  import { Listing } from './listing.svelte';
  import NasPath from './NasPath.svelte';
  import NasSearch from './NasSearch.svelte';
  import type { Team } from './team.svelte';

  let { team, depot, route }: { team: Team; depot: Depot; route: NasRoute } = $props();

  // The page is made again for another address.
  const listing = untrack(() => new Listing(depot.id, route, hrefOf(route), () => team.expired()));
  let lines = $state<HTMLElement>();
  let end = $state<HTMLElement>();

  const SORTS: Sort[] = ['name', 'size', 'date'];
  const flat = $derived(isFlat(route));
  const order = $derived(orderOf(route));
  const folder = $derived(split(route.folder ?? ''));
  const page = $derived(listing.page);
  const of = $derived(team.projects.find((one) => one.id === route.project));
  const near = $derived(flat || !page ? null : nearExports(of, route.folder ?? '', page.entries));
  const project = $derived(
    page?.project?.name ??
      team.projects.find((one) => one.id === route.project)?.title ??
      team.projects.find((one) => one.id === route.project)?.name ??
      '',
  );
  const place = $derived(folder.name || project || depot.name);
  const title = $derived(
    route.search
      ? t('nas.found', { search: route.search })
      : route.absent
        ? t('nas.absent_title')
        : route.versions
          ? t('nas.versions')
          : place,
  );
  /** The folder where the search or the list of the absent ones began. */
  const from = $derived.by(() => {
    const next: NasRoute = { ...route };
    delete next.search;
    delete next.absent;
    return next;
  });

  interface Shown {
    /** Unique in the list. */
    id: string;
    name: string;
    above: string;
    to: NasRoute;
    size: number;
    at: number;
    isFolder: boolean;
    line: Line | null;
  }

  function show(entry: DepotEntry): Shown {
    const base: NasRoute = { page: 'nas' };
    if (route.depot !== undefined) base.depot = route.depot;
    if (entry.kind !== 'file') {
      const within: NasRoute = { ...base, project: route.project! };
      const path = entry.kind === 'folder' ? [route.folder, entry.name] : [];
      // The sort stays from one folder to the next.
      if (route.sort) within.sort = route.sort;
      if (route.desc) within.desc = true;
      return {
        id: entry.kind === 'folder' ? `/${entry.name}` : '/',
        name: entry.kind === 'folder' ? entry.name : t('nas.versions'),
        above: '',
        to:
          entry.kind === 'folder'
            ? { ...within, folder: path.filter(Boolean).join('/') }
            : { ...base, project: route.project!, versions: true },
        size: entry.bytes,
        at: entry.changed_at,
        isFolder: true,
        line: lack(entry, depot) ?? {
          text: t('nas.file_count', { n: entry.files }),
          tone: 'muted',
        },
      };
    }
    const at = split(entry.path ?? '');
    const to: NasRoute = { ...base, project: entry.project };
    if (entry.path !== null) to.file = entry.path;
    else to.version = entry.version ?? 0;
    const where = [route.project === undefined ? entry.project_name : '', at.folder];
    return {
      id: `${entry.project}/${entry.path ?? entry.version}`,
      name:
        entry.path === null
          ? flat
            ? t('safety.version', { number: entry.version ?? 0 })
            : t('history.revision', { revision: entry.version ?? 0 })
          : at.name,
      above: flat ? where.filter(Boolean).join(' / ') : '',
      to,
      size: entry.size,
      at: entry.changed_at,
      isFolder: false,
      line: stateLine(entry.state, depot),
    };
  }

  /** Another order is not another place to come back to. */
  const sortBy = (next: NasRoute) => window.location.replace(hrefOf(next));

  function follow(event: MouseEvent, one: Shown) {
    // Another tab leaves this one as it is.
    if (!event.ctrlKey && !event.metaKey && !event.shiftKey) {
      listing.leave(one.id, hrefOf(one.to));
    }
  }

  /** The arrows go from line to line, like in a folder of the system. */
  function move(event: KeyboardEvent) {
    const links = [...(lines?.querySelectorAll<HTMLElement>('a[data-line]') ?? [])];
    const at = links.indexOf(document.activeElement as HTMLElement);
    const to = {
      ArrowDown: at + 1,
      ArrowUp: at - 1,
      Home: 0,
      End: links.length - 1,
    }[event.key];
    if (at >= 0 && to !== undefined && !event.altKey && !event.ctrlKey && !event.metaKey) {
      event.preventDefault();
      links[to]?.focus();
    }
  }

  onMount(() => {
    void listing.open(() => lines);
  });
  again(
    () => team.now,
    () => listing.follow(),
  );
  // The next page comes before one reaches the end. The button does the same.
  $effect(() => {
    if (end) {
      const watcher = new IntersectionObserver(
        (seen) => {
          if (seen.some((one) => one.isIntersecting)) {
            listing.more();
          }
        },
        { rootMargin: '800px' },
      );
      watcher.observe(end);
      return () => watcher.disconnect();
    }
  });
</script>

<NasPath
  {depot}
  {route}
  project={page?.project ?? null}
  folder={flat ? (route.folder ?? '') : route.folder ? folder.folder : route.versions ? '' : null}
/>
<Head {title} />

<div class="tools">
  <NasSearch
    route={from}
    label={route.project === undefined
      ? t('nas.search_all')
      : t('nas.search_in', { folder: place })}
  />
  <label class="order">
    <span>{t('nas.sort')}</span>
    <select
      value="{order.sort}{order.desc ? '-' : ''}"
      onchange={(event) => {
        const [sort = 'name', down] = event.currentTarget.value.split('-');
        sortBy(sorted(route, sort as Sort, down !== undefined));
      }}
    >
      <option value="name">{t('nas.sort.name')}</option>
      <option value="name-">{t('nas.sort.name_down')}</option>
      <option value="size-">{t('nas.sort.size_down')}</option>
      <option value="size">{t('nas.sort.size')}</option>
      <option value="date-">{t('nas.sort.date_down')}</option>
      <option value="date">{t('nas.sort.date')}</option>
    </select>
  </label>
</div>

<div class="told" aria-live="polite">
  {#if listing.error}
    <p role="alert">
      {listing.error}
      <button class="link" onclick={listing.retry}>{t('common.retry')}</button>
    </p>
  {/if}
  {#if !page}
    {#if !listing.error}<p class="muted">{t('history.working.list')}</p>{/if}
  {:else if page.entries.length === 0}
    <p class="muted">
      {t(route.search ? 'nas.not_found' : route.absent ? 'nas.none_absent' : 'nas.empty')}
    </p>
  {:else if page.totals}
    {const line = $derived(route.absent ? null : lack(page.totals, depot))}
    <p class="muted">
      {t('nas.files', { n: page.totals.files, size: fileSize(page.totals.bytes) })}{#if line},
        <span class={line.tone}>{line.text}</span>{/if}
    </p>
  {/if}
  {#if flat}
    <a class="stop" href={hrefOf(route.project === undefined ? { page: 'nas' } : from)}>
      {t(route.project === undefined ? 'nas.search_stop_all' : 'nas.search_stop')}
    </a>
  {/if}
</div>

{#if near !== null && of}
  <p class="warn wide">{t('nas.near_exports', { near, folder: foldersOf(of).exports })}</p>
{/if}

{#if page && page.entries.length > 0}
  <table class="lines">
    <thead>
      <tr>
        {#each SORTS as sort (sort)}
          <th
            class={sort}
            aria-sort={order.sort === sort ? (order.desc ? 'descending' : 'ascending') : 'none'}
          >
            <button class="link" onclick={() => sortBy(sorted(route, sort))}>
              {t(`nas.sort.${sort}`)}{#if order.sort === sort}<span aria-hidden="true">
                  &nbsp;{order.desc ? '↓' : '↑'}
                </span>{/if}
            </button>
          </th>
          {#if sort === 'name'}<th>{t('nas.state')}</th>{/if}
        {/each}
      </tr>
    </thead>
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <tbody bind:this={lines} onkeydown={move}>
      {#each page.entries as entry (entry)}
        {const one = $derived(show(entry))}
        <tr>
          <td class="name">
            <div>
              {#if one.isFolder}
                <svg viewBox="0 0 16 13" aria-hidden="true">
                  <path d="M1 11.5v-10h5l1.5 2H15v8z" />
                </svg>
                <span class="sr">{t('nas.folder')}</span>
              {/if}
              <span class="of">
                <a
                  class={{ file: !one.isFolder }}
                  data-line={one.id}
                  href={hrefOf(one.to)}
                  onclick={(event) => follow(event, one)}
                >
                  {one.name}
                </a>
                {#if one.above}<small>{one.above}</small>{/if}
              </span>
            </div>
          </td>
          <td class="state {one.line?.tone ?? ''}">{one.line?.text ?? ''}</td>
          <td class="size muted">{fileSize(one.size)}</td>
          <td class="date muted">{whenText(one.at, team.now)}</td>
        </tr>
      {/each}
    </tbody>
  </table>
  {#if page.next}
    <p class="actions end" bind:this={end}>
      <button onclick={listing.more} disabled={listing.working !== null}>
        {t('safety.more')}
      </button>
      {#if page.totals && flat}
        <small>{t('nas.shown', { shown: page.entries.length, n: page.totals.files })}</small>
      {/if}
    </p>
  {/if}
{/if}

<style>
  .tools {
    display: flex;
    flex-wrap: wrap;
    align-items: end;
    justify-content: space-between;
    gap: 12px;
  }
  .tools > :global(form) {
    flex: 1 1 260px;
  }
  .order {
    display: none;
  }
  .told {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 16px;
    align-items: baseline;
    min-height: 24px;
    margin: 14px 0 8px;
  }
  .stop {
    font-weight: 400;
  }
  th .link {
    font-size: 12px;
    font-weight: 400;
    color: var(--muted);
    text-decoration-color: transparent;
    white-space: nowrap;
  }
  th[aria-sort$='ending'] .link {
    color: var(--fg);
  }
  .name {
    width: 55%;
  }
  .name div {
    display: flex;
    gap: 9px;
  }
  svg {
    flex: none;
    width: 16px;
    height: 13px;
    margin-top: 4px;
    fill: none;
    stroke: var(--muted);
    stroke-width: 1.4;
    stroke-linejoin: round;
  }
  .of {
    min-width: 0;
  }
  .of small {
    display: block;
  }
  a.file {
    font-weight: 400;
  }
  td a {
    text-decoration-color: transparent;
  }
  .state {
    white-space: nowrap;
  }
  .size,
  .date {
    text-align: right;
    white-space: nowrap;
  }
  .end {
    margin-top: 14px;
  }
  /* The heads of the table are not there: the order has a list. */
  @media (max-width: 640px) {
    .order {
      display: flex;
      flex: 1 1 100%;
      align-items: center;
      font-weight: 400;
    }
    .order span {
      flex: none;
    }
    table.lines tr {
      grid-template-columns: auto auto minmax(0, 1fr);
      gap: 2px 12px;
    }
    td.name {
      grid-column: 1 / -1;
    }
    .state {
      order: 1;
    }
    .size {
      order: 2;
    }
    .date {
      order: 3;
    }
    td.state,
    td.size,
    td.date {
      font-size: 13px;
    }
  }
</style>
