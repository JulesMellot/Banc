<!-- One export to show: the server reads it first, to say who can watch it. -->
<script lang="ts">
  import { api, ApiError, type ReviewLink, type ReviewMovie } from '../lib/api';
  import { exportName } from '../lib/folders';
  import { errorMessage } from '../lib/format';
  import { lengthText, rateText } from '../lib/frames';
  import { t } from '../lib/i18n';
  import { receiving, titleOf, warningsOf, worthRetrying } from '../lib/links';
  import type { Team } from './team.svelte';

  let {
    team,
    project,
    path,
    links,
    direct,
    made,
    cancel,
  }: {
    team: Team;
    project: number;
    path: string;
    links: ReviewLink[];
    /** The video goes straight from the NAS when it can. */
    direct: boolean;
    made: (text: string, address?: string) => Promise<void>;
    cancel: () => void;
  } = $props();

  const DAYS = [7, 30, 90, 365];

  let movie = $state<ReviewMovie | null>(null);
  let refused = $state('');
  let passing = $state(true);
  /** 0: a new link. */
  let target = $state(0);
  // svelte-ignore state_referenced_locally
  let title = $state(titleOf(path));
  let days = $state(30);
  let locked = $state(false);
  let password = $state('');
  let busy = $state(false);

  const others = $derived(receiving(links, path, team.now));

  async function look() {
    refused = '';
    try {
      movie = await api.lookAtExport(project, path);
    } catch (e) {
      refused = errorMessage(e);
      passing = worthRetrying(e instanceof ApiError ? e.code : '');
    }
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    await team.attempt(async () => {
      const into = others.find((link) => link.id === target);
      if (into) {
        const number = await api.addReviewVersion(into.id, path);
        await made(t('links.added', { number, title: into.title }));
        return;
      }
      const link = { project, path, title: title.trim(), days };
      const { address } = await api.createReview(locked ? { ...link, password } : link);
      await made(t('links.created', { title: link.title }), address);
    });
    busy = false;
  }

  $effect(() => {
    void look();
  });
</script>

<div class="stack">
  <h2>{t('links.new', { name: exportName(path) })}</h2>
  {#if refused}
    <p role="alert">{refused}</p>
    <div class="actions">
      {#if passing}<button onclick={look}>{t('common.retry')}</button>{/if}
      <button class="link" onclick={cancel}>{t('common.cancel')}</button>
    </div>
  {:else if !movie}
    <p class="muted" aria-live="polite">{t('links.reading')}</p>
  {:else}
    <p class="muted">
      {t('links.movie', {
        width: movie.width,
        height: movie.height,
        rate: rateText(movie.rate),
        length: lengthText(movie),
      })}
    </p>
    {#each warningsOf(movie) as warning (warning)}<p class="warn">{t(warning)}</p>{/each}
    <form onsubmit={submit}>
      {#if others.length > 0}
        <label>
          {t('links.where')}
          <select bind:value={target}>
            <option value={0}>{t('links.where_new')}</option>
            {#each others as link (link.id)}
              <option value={link.id}>{t('links.where_version', { title: link.title })}</option>
            {/each}
          </select>
          {#if target !== 0}<small>{t('links.version_help')}</small>{/if}
        </label>
      {/if}
      {#if target === 0}
        <label>
          {t('links.title')}
          <input bind:value={title} required maxlength="120" autocomplete="off" />
          <small>{t('links.title_help')}</small>
        </label>
        <label>
          {t('links.days')}
          <select bind:value={days}>
            {#each DAYS as n (n)}<option value={n}>{t('links.days_value', { n })}</option>{/each}
          </select>
        </label>
        <label class="check">
          <input type="checkbox" bind:checked={locked} />
          {t('links.private')}
        </label>
        {#if locked}
          <label>
            {t('links.password')}
            <input
              bind:value={password}
              required
              minlength="8"
              maxlength="200"
              autocomplete="off"
              spellcheck="false"
            />
            <small>{t('links.password_help')}</small>
          </label>
        {/if}
      {/if}
      {#if direct}<small>{t('links.direct_help')}</small>{/if}
      <div class="actions">
        <button type="submit" class="primary" disabled={busy} aria-busy={busy}>
          {t(busy ? 'links.creating' : target === 0 ? 'links.create' : 'links.add')}
        </button>
        <button type="button" class="link" onclick={cancel}>{t('common.cancel')}</button>
      </div>
    </form>
  {/if}
</div>

<style>
  form {
    width: 100%;
    margin-top: 8px;
  }
</style>
