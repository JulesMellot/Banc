<!-- All the clips of the shoot, by day: one field that finds a clip in any of
     them, a jump to each day, and the clip in big once it is chosen. -->
<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';

  import type { Commands } from '../lib/agent';
  import type { Project } from '../lib/api';
  import { cardName } from '../lib/cards';
  import { t } from '../lib/i18n';
  import { around, shotDays, shotName, wantedClips } from '../lib/shots';
  import { dateText } from '../lib/when';
  import type { Clips } from './clips.svelte';
  import ClipView from './ClipView.svelte';
  import type { CardDesk } from './desk.svelte';
  import { frames } from './frames';
  import type { Projects } from './projects.svelte';
  import ShotGrid from './ShotGrid.svelte';

  let {
    banc,
    projects,
    project,
    desk,
    clips,
    card = $bindable(),
  }: {
    banc: Commands;
    projects: Projects;
    project: Project;
    desk: CardDesk;
    clips: Clips;
    /** The folder of the one card to show. */
    card: string | null;
  } = $props();

  let typed = $state('');
  let good = $state(false);
  let open = $state<string | null>(null);
  let page: HTMLElement;
  let look = $state<HTMLElement>();
  /** The height of the line of days, that stays over the page. */
  let over = $state(0);
  /** Where the page was before a clip was opened. */
  let left = 0;

  const all = $derived(clips.list ?? []);
  const seeks = $derived(typed.trim() !== '' || good);
  const days = $derived(
    shotDays(wantedClips(all, { typed, good, card }), project.layout ?? 'classic', desk.cards),
  );
  const count = $derived(days.reduce((sum, day) => sum + day.count, 0));
  /** Why the page is empty. */
  const nothing = $derived(
    typed.trim() !== '' ? 'find.none' : good ? 'shots.no_good' : 'shots.none_of_card',
  );
  const shown = $derived(open === null ? null : around(days, open));
  const only = $derived(desk.cards.find((one) => one.folder === card));
  const onlyName = $derived(only ? cardName(only) : null);

  onMount(() => {
    frames.again();
    void clips.look();
  });
  // A card that is being copied, a proxy that arrived.
  const changes = $derived(
    `${desk.cards.map((one) => one.copied).join(' ')} ${JSON.stringify(projects.states[project.name]?.at)}`,
  );
  $effect(() => {
    void changes;
    untrack(() => {
      if (clips.list !== null) void clips.look();
    });
  });

  const scroller = () => page.closest('main');
  const top = () => scroller()?.scrollTo({ top: 0 });

  async function show(path: string) {
    if (open === null) left = scroller()?.scrollTop ?? 0;
    open = path;
    await tick();
    top();
    look?.focus({ preventScroll: true });
  }

  async function close() {
    const path = open;
    open = null;
    await tick();
    scroller()?.scrollTo({ top: left });
    const tile = page.querySelector<HTMLElement>(`[data-path="${CSS.escape(path ?? '')}"]`);
    tile?.focus({ preventScroll: true });
    tile?.scrollIntoView({ block: 'nearest' });
  }

  function onkeydown(event: KeyboardEvent) {
    // Those of the note and of the player stay theirs.
    if (shown === null || (event.target as Element).closest('textarea, input, video')) return;
    const next = { ArrowLeft: shown.before, ArrowRight: shown.after }[event.key];
    if (event.key === 'Escape') void close();
    else if (next) void show(next.path);
  }
</script>

<svelte:window {onkeydown} />

<div bind:this={page}>
  {#if shown?.clip}
    {const clip = $derived(shown.clip)}
    <div class="look" bind:this={look} tabindex="-1" role="region" aria-label={shotName(clip.path)}>
      <header class="head">
        <h1>{shotName(clip.path)}</h1>
        <div class="actions">
          <button
            onclick={() => shown.before && show(shown.before.path)}
            disabled={!shown.before}
            aria-label={t('shots.before')}
            title={t('shots.before')}
          >
            ←
          </button>
          <button
            onclick={() => shown.after && show(shown.after.path)}
            disabled={!shown.after}
            aria-label={t('shots.after')}
            title={t('shots.after')}
          >
            →
          </button>
          <button onclick={close}>{t('common.close')}</button>
        </div>
      </header>
      {#key clip.path}
        <ClipView {banc} {projects} {project} {clip} onNoted={clips.note} />
      {/key}
    </div>
  {/if}

  <div hidden={shown?.clip != null}>
    <h1 class={{ sr: all.length > 0 }}>{t('shots.title')}</h1>
    {#if clips.error}
      <p role="alert">
        {clips.error}
        <button class="link" onclick={clips.look}>{t('common.retry')}</button>
      </p>
    {/if}
    {#if clips.list === null}
      {#if !clips.error}<p class="muted">{t('find.looking')}</p>{/if}
    {:else if all.length === 0}
      <p class="nothing">{t('shots.none')}</p>
    {:else}
      <div class="search">
        <input
          type="search"
          bind:value={typed}
          maxlength="120"
          autocomplete="off"
          spellcheck="false"
          aria-label={t('find.label')}
          placeholder={t('find.placeholder')}
          oninput={top}
        />
        <button aria-pressed={good} onclick={() => ((good = !good), top())}>
          {t('shots.good')}
        </button>
      </div>
      {#if card !== null}
        <p class="only">
          <button onclick={() => (card = null)}>
            {onlyName ? t(onlyName.key, onlyName.values) : card}
            <span aria-hidden="true">✕</span>
            <span class="sr">{t('shots.all')}</span>
          </button>
        </p>
      {:else if days.length > 1}
        <div class="days" bind:clientHeight={over} role="group" aria-label={t('shots.jump')}>
          {#each days as { day } (day)}
            <button
              onclick={() => page.querySelector(`#shots-${day ?? 'other'}`)?.scrollIntoView()}
            >
              {day === null ? t('shots.no_day') : t('today.day', { day })}
            </button>
          {/each}
        </div>
      {/if}
      <p class="sr" role="status">{seeks ? t('find.count', { n: count }) : ''}</p>
      {#if count === 0}
        <p class="nothing">{t(nothing)}</p>
      {/if}
      {#each days as day (day.day)}
        <section id="shots-{day.day ?? 'other'}" style:scroll-margin-top="{over}px">
          <header>
            <h2>{day.day === null ? t('shots.no_day') : t('today.day', { day: day.day })}</h2>
            <span class="muted">
              {day.at === null ? '' : `${dateText(day.at)}, `}{t('shots.count', { n: day.count })}
            </span>
          </header>
          {#each day.cards as one (one.folder)}
            <div class="card">
              <h3>{one.name ? t(one.name.key, one.name.values) : t('report.no_camera')}</h3>
              <span class="muted">{t('shots.count', { n: one.clips.length })}</span>
            </div>
            <ShotGrid
              project={project.name}
              clips={one.clips}
              day={seeks ? day.day : null}
              onOpen={(clip) => show(clip.path)}
            />
          {/each}
        </section>
      {/each}
    {/if}
  </div>
</div>

<style>
  .look {
    outline: none;
  }
  .look .head {
    align-items: center;
    margin-bottom: 8px;
  }
  .look .actions {
    flex: none;
    flex-wrap: nowrap;
    gap: 8px;
  }
  .search {
    display: flex;
    gap: 10px;
  }
  .search input {
    flex: 1;
    min-width: 0;
    min-height: 48px;
    padding: 10px 14px;
    font-size: 17px;
  }
  .search button {
    flex: none;
    min-height: 48px;
  }
  button[aria-pressed='true'] {
    color: var(--bg);
    background: var(--fg);
  }
  /* It stays in sight: a day is one click away from anywhere. */
  .days {
    position: sticky;
    top: -24px;
    z-index: 1;
    display: flex;
    gap: 6px;
    overflow-x: auto;
    scrollbar-width: thin;
    margin: 6px -26px 0;
    padding: 8px 26px;
    background: var(--bg);
  }
  .days button {
    flex: none;
  }
  .only {
    margin-top: 12px;
  }
  .only span {
    margin-left: 6px;
  }
  .nothing {
    margin-top: 14px;
    color: var(--muted);
  }
  section {
    margin-top: 14px;
  }
  section + section {
    margin-top: 28px;
    padding-top: 18px;
    border-top: 1px solid var(--line);
  }
  section header {
    display: flex;
    flex-wrap: wrap;
    gap: 2px 12px;
    align-items: baseline;
  }
  h2 {
    font-size: 25px;
    font-weight: 680;
    font-stretch: 112%;
  }
  .card {
    display: flex;
    gap: 14px;
    align-items: baseline;
    margin-top: 18px;
  }
  h3 {
    font-size: 15px;
  }
  @media (max-width: 760px) {
    .search input,
    .search button {
      min-height: 42px;
    }
    .search input {
      font-size: 15px;
    }
    .look h1 {
      font-size: 20px;
    }
  }
</style>
