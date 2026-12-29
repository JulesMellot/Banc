<!-- The links of a project: who can watch which export, and until when. -->
<script lang="ts">
  import { api, type ReviewLink, type ReviewWay } from '../lib/api';
  import { t } from '../lib/i18n';
  import { stateOf } from '../lib/links';
  import { dayText, whenText } from '../lib/when';
  import NewLink from './NewLink.svelte';
  import Secret from './Secret.svelte';
  import type { Team } from './team.svelte';

  let {
    team,
    project,
    sharing = $bindable(null),
  }: { team: Team; project: number; sharing: string | null } = $props();

  const MONTH = 30;

  let links = $state<ReviewLink[] | null>(null);
  let way = $state<ReviewWay | null>(null);
  let busy = $state(false);
  /** What has just been done: an address is shown once. */
  let done = $state<{ text: string; address?: string } | null>(null);

  async function read() {
    await team.attempt(async () => {
      [links, way] = await Promise.all([api.reviews(project), api.reviewWay()]);
    });
  }

  async function act(action: () => Promise<void>) {
    busy = true;
    if (await team.attempt(action)) {
      await read();
    }
    busy = false;
  }

  async function made(text: string, address?: string) {
    sharing = null;
    done = { text, address };
    await read();
  }

  async function renew(link: ReviewLink) {
    const { title } = link;
    if (
      stateOf(link, team.now) !== 'open' ||
      (await team.asking.ask(
        t('links.renew'),
        t('links.renew_confirm', { title }),
        'links.renew_yes',
      ))
    ) {
      await act(async () => {
        const { address } = await api.renewReview(link.id, MONTH);
        done = { text: t('links.created', { title }), address };
      });
    }
  }

  async function cut({ id, title }: ReviewLink) {
    const name = t('links.cut_title', { title });
    if (await team.asking.ask(name, t('links.cut_confirm'), 'links.cut_yes', true)) {
      await act(() => api.cutReview(id));
    }
  }

  $effect(() => {
    void read();
  });
</script>

{#if sharing}
  {#key sharing}
    <NewLink
      {team}
      {project}
      path={sharing}
      links={links ?? []}
      direct={way !== null && way.allowed && way.possible}
      {made}
      cancel={() => (sharing = null)}
    />
  {/key}
{:else}
  {#if done}
    <div class="stack done" aria-live="polite">
      <p>
        {done.text}
        {#if done.address}<strong>{t('links.once')}</strong>{/if}
      </p>
      {#if done.address}
        <Secret value={done.address} copy="links.copy" />
        <button class="link" onclick={() => (done = null)}>{t('links.done')}</button>
      {/if}
    </div>
  {/if}
  {#if links === null}
    <p class="muted">{t('history.working.list')}</p>
  {:else if links.length === 0}
    <p class="muted wide">{t('links.none')}</p>
  {:else}
    <ul class="plain lines">
      {#each links as link (link.id)}
        {const state = $derived(stateOf(link, team.now))}
        <li>
          <div>
            <strong>{link.title}</strong>
            <p class="muted">
              {state === 'open'
                ? t('links.open', { day: dayText(link.expires_at, team.now) })
                : t(state === 'cut' ? 'links.cut_state' : 'links.ended')}{link.private
                ? `, ${t('links.with_password')}`
                : ''}{link.versions.length > 1
                ? `, ${t('links.versions', { n: link.versions.length })}`
                : ''}
            </p>
            <p class="muted">
              {link.watched_at === null
                ? t('links.never_watched')
                : `${t('links.watched', { when: whenText(link.watched_at, team.now) })}, ${t(
                    link.watched_direct ? 'links.way_direct' : 'links.way_server',
                  )}`}
              {#if link.comments > 0}
                <br />{t('links.comments', { n: link.comments })}{#if link.unseen > 0},
                  <strong class="new">{t('links.unseen', { n: link.unseen })}</strong>{/if}
              {/if}
            </p>
          </div>
          <div class="actions">
            {#if state === 'open' || link.comments > 0}
              <a href="/review/#team-{link.id}" target="_blank" rel="noreferrer">
                {t(state === 'open' ? 'links.watch' : 'links.read')}
              </a>
            {/if}
            {#if state !== 'cut'}
              <button
                class="link"
                disabled={busy}
                onclick={() => act(() => api.prolongReview(link.id, MONTH))}
              >
                {t('links.prolong')}
              </button>
            {/if}
            <button class="link" disabled={busy} onclick={() => renew(link)}>
              {t('links.renew')}
            </button>
            {#if state === 'open'}
              <button class="link danger" disabled={busy} onclick={() => cut(link)}>
                {t('links.cut')}
              </button>
            {/if}
          </div>
        </li>
      {/each}
    </ul>
  {/if}
  {#if way?.possible}
    <div class="way">
      <label class="check">
        <input
          type="checkbox"
          checked={way.allowed}
          disabled={busy}
          onchange={(event) => {
            const allowed = event.currentTarget.checked;
            void act(() => api.setReviewWay(allowed));
          }}
        />
        {t('links.direct')}
      </label>
      <small>{t('links.direct_help')}</small>
    </div>
  {:else if way}
    <p class="muted way">{t('links.direct_never')}</p>
  {/if}
{/if}

<style>
  .done {
    max-width: 640px;
    margin-bottom: 22px;
  }
  li {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 6px 24px;
    align-items: start;
  }
  strong {
    overflow-wrap: anywhere;
  }
  .way {
    max-width: 640px;
    margin-top: 26px;
  }
  .way small {
    display: block;
    margin-top: 4px;
    color: var(--muted);
  }
  .new {
    color: var(--accent);
  }
  .actions {
    justify-content: flex-end;
  }
  @media (max-width: 820px) {
    li {
      grid-template-columns: minmax(0, 1fr);
    }
    .actions {
      justify-content: flex-start;
    }
  }
</style>
