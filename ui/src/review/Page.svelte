<!-- Someone from outside of the team opens a link. One video, and nothing
     about the server nor the project it comes from. -->
<script lang="ts">
  import { t } from '../lib/i18n';
  import {
    canPlay,
    mayBeSilent,
    placeOf,
    troubleOf,
    type Shown,
    type Version,
  } from '../lib/player';
  import { Refused, videoOf, viewer, type Code } from '../lib/viewer';
  import Player from './Player.svelte';

  /** Between two looks at the link. Shorter while the video is missing. */
  const CALM = 60_000;
  const ANXIOUS = 10_000;
  /** Before each new try at a video that stopped. Then a person decides: a
      depot that receives a large file can stay silent for some seconds. */
  const PAUSES = [500, 2000, 5000];

  function storage(): Storage | null {
    try {
      return window.localStorage;
    } catch {
      return null;
    }
  }
  const server = viewer((input, init) => fetch(input, init), storage());
  const place = placeOf(window.location.hash);
  const probe = document.createElement('video');

  let view = $state('');
  let shown = $state<Shown | null>(null);
  let refused = $state<Code | null>(place ? null : 'review_gone');
  /** The link has a password, and this page still needs it. */
  let locked = $state(false);
  let password = $state('');
  let busy = $state(false);
  let chosen = $state(0);
  let frame = $state(0);
  let failed = $state(false);
  let blind = $state<number[]>([]);
  let round = $state(0);
  let tries = 0;

  const version = $derived<Version | undefined>(
    shown?.versions.find((one) => one.number === chosen) ?? shown?.versions.at(-1),
  );
  const playable = $derived(
    version !== undefined &&
      !blind.includes(version.number) &&
      canPlay(version, (type) => probe.canPlayType(type)),
  );
  const trouble = $derived(version ? troubleOf(version, playable, failed) : null);

  function refuse(error: unknown) {
    const code = error instanceof Refused ? error.code : 'network';
    locked = ['password_required', 'review_bad_password', 'wait'].includes(code);
    refused = code;
    if (code === 'review_gone') shown = null;
  }

  async function open(secret?: string) {
    if (!place) return;
    busy = true;
    try {
      if (place.kind === 'team') {
        shown = await server.look(place.view);
        view = place.view;
      } else {
        ({ view, shown } = await server.open(place.token, secret));
      }
      refused = null;
      locked = false;
      document.title = shown.title;
    } catch (error) {
      refuse(error);
    }
    busy = false;
  }

  /** The depot comes back, a version arrives, or the link is cut. */
  async function look() {
    if (view === '' || document.visibilityState !== 'visible') return;
    try {
      const next = await server.look(view);
      const before = shown?.versions.find((one) => one.number === version?.number)?.state;
      const after = next.versions.find((one) => one.number === version?.number)?.state;
      if (before !== 'ready' && after === 'ready') {
        failed = false;
        tries = 0;
      }
      shown = next;
    } catch (error) {
      // One lost request does not take the video away.
      if (!(error instanceof Refused) || error.code !== 'network') {
        shown = null;
        await open();
      }
    }
  }

  async function broken() {
    await look();
    const pause = PAUSES[tries];
    if (pause === undefined || version?.state !== 'ready') {
      failed = true;
      return;
    }
    tries += 1;
    window.setTimeout(() => (round += 1), pause);
  }

  function again() {
    tries = 0;
    failed = false;
    round += 1;
  }

  $effect(() => {
    void open();
  });
  $effect(() => {
    const timer = window.setInterval(look, trouble?.retry === false ? ANXIOUS : CALM);
    return () => window.clearInterval(timer);
  });
</script>

<svelte:document onvisibilitychange={look} />

{#if shown && version}
  <div class="page">
    <header>
      <h1>{shown.title}</h1>
      {#if shown.versions.length > 1}
        <select
          aria-label={t('review.versions')}
          value={version.number}
          onchange={(event) => {
            chosen = Number(event.currentTarget.value);
            failed = false;
          }}
        >
          {#each [...shown.versions].reverse() as one (one.number)}
            <option value={one.number}>{t('review.version', { number: one.number })}</option>
          {/each}
        </select>
      {/if}
    </header>
    <main>
      {#if trouble}
        <div class="trouble" role="status">
          <h2>{t(trouble.title)}</h2>
          <p class="muted">{t(trouble.text)}</p>
          {#if trouble.retry}<button onclick={again}>{t('review.retry')}</button>{/if}
        </div>
      {:else}
        {#key `${version.number} ${round}`}
          <Player
            source={videoOf(view, version.number)}
            {version}
            bind:frame
            onfailed={broken}
            onshown={() => (tries = 0)}
            onblind={() => (blind = [...blind, version.number])}
          />
        {/key}
      {/if}
    </main>
    <footer>
      {#if !trouble && mayBeSilent(version.sound)}<p class="muted">{t('review.silent')}</p>{/if}
      {#if !trouble}
        <details class="keys">
          <summary>{t('review.keys')}</summary>
          <dl>
            {#each ['space', 'arrows', 'shift', 'jkl', 'others'] as const as key (key)}
              <div>
                <dt>{t(`review.key.${key}`)}</dt>
                <dd>{t(`review.key.${key}_text`)}</dd>
              </div>
            {/each}
          </dl>
        </details>
      {/if}
    </footer>
  </div>
{:else}
  <main class="alone">
    {#if locked}
      <h1>{t('review.password_title')}</h1>
      <p class="muted">{t('review.password_text')}</p>
      <form onsubmit={(event) => (event.preventDefault(), void open(password))}>
        <label>
          {t('review.password')}
          <!-- svelte-ignore a11y_autofocus -->
          <input
            type="password"
            bind:value={password}
            required
            maxlength="200"
            autocomplete="off"
            autofocus
          />
        </label>
        {#if refused === 'review_bad_password'}
          <p role="alert">{t('review.password_wrong')}</p>
        {:else if refused === 'wait'}
          <p role="alert">{t('review.wait')}</p>
        {/if}
        <button class="primary" disabled={busy || password === ''} aria-busy={busy}>
          {t(busy ? 'review.opening' : 'review.password_open')}
        </button>
      </form>
    {:else if refused === 'network'}
      <h1>{t('review.network')}</h1>
      <p class="muted">{t('review.network_text')}</p>
      <button class="primary" onclick={() => open()} disabled={busy}>{t('review.retry')}</button>
    {:else if refused}
      <h1>{t('review.gone')}</h1>
      <p class="muted">
        {t(
          place?.kind === 'team' && refused === 'review_closed'
            ? 'review.sign_in'
            : 'review.gone_text',
        )}
      </p>
    {:else}
      <p class="muted" aria-live="polite">{t('review.opening')}</p>
    {/if}
  </main>
{/if}

<style>
  .page {
    display: grid;
    grid-template-rows: auto minmax(0, 1fr) auto;
    height: 100dvh;
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    min-height: 52px;
    padding: 8px 14px;
  }
  header h1 {
    font-size: 17px;
  }
  header select {
    width: auto;
    flex: none;
  }
  main {
    min-width: 0;
    min-height: 0;
  }
  .trouble,
  .alone {
    display: grid;
    gap: 10px;
    align-content: center;
    justify-items: start;
    max-width: 480px;
    height: 100%;
    margin: 0 auto;
    padding: 24px 20px;
  }
  .trouble button,
  .alone > button,
  .alone form {
    margin-top: 10px;
  }
  .alone {
    min-height: 90dvh;
  }
  .alone form {
    width: 100%;
  }
  footer {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 24px;
    padding: 0 14px 10px;
  }
  dl {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 22px;
    margin: 6px 0 0;
  }
  dl div {
    display: flex;
    gap: 8px;
  }
  dt {
    font-weight: 600;
  }
  dd {
    margin: 0;
    color: var(--muted);
  }
  summary {
    font-weight: 400;
    color: var(--muted);
  }
  @media (max-width: 700px) {
    .page {
      height: auto;
    }
    /* Nobody types on a phone. */
    .keys {
      display: none;
    }
  }
</style>
