<!-- Someone from outside of the team opens a link. One video, and nothing
     about the server nor the project it comes from. -->
<script lang="ts">
  import { untrack } from 'svelte';

  import {
    drawingAt,
    threadsOf,
    type Comment,
    type NewComment,
    type Thread,
  } from '../lib/comments';
  import { Direct } from '../lib/direct';
  import type { Ink, Stroke, Tool } from '../lib/drawing';
  import { feed, type Asked } from '../lib/feed';
  import { hold } from '../lib/holding';
  import { t } from '../lib/i18n';
  import {
    canPlay,
    mayBeSilent,
    placeOf,
    rateOf,
    troubleOf,
    type Shown,
    type Version,
  } from '../lib/player';
  import { Route } from '../lib/route';
  import { Refused, videoOf, viewer, type Code } from '../lib/viewer';
  import Comments from './Comments.svelte';
  import Player from './Player.svelte';
  import Say from './Say.svelte';

  /** Between two looks at the link. Shorter while the video is missing. */
  const CALM = 60_000;
  const ANXIOUS = 10_000;
  const NAME = 'banc-review-name';
  /** Before each new try at a video that stopped. Then a person decides: a
      depot that receives a large file can stay silent for some seconds. */
  const PAUSES = [500, 2000, 5000];
  /** The service worker hears the page this often, and stays. */
  const PRESENT = 10_000;
  /** For a picture to come through it. Then the video is asked from the server,
      without it. */
  const UNSEEN = 8000;

  function storage(): Storage | null {
    try {
      return window.localStorage;
    } catch {
      return null;
    }
  }
  /** From the first instant, beside the opening of the link: it takes as long
      as that, and the video waits for both. */
  const held = hold(navigator.serviceWorker, 'RTCPeerConnection' in window);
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
  /** The requests of the video do not come to this page. */
  let plain = $state(true);
  /** A picture came through the service worker: it works in this browser. */
  let proven = false;
  let route: Route | null = null;

  let player = $state<Player>();
  let paused = $state(true);
  let comments = $state.raw<Comment[]>([]);
  let now = $state(Date.now() / 1000);
  let opened = $state<number | null>(null);
  let problem = $state<'send' | 'slow' | 'full' | null>(null);
  /** The comment being written. */
  let text = $state('');
  let name = $state(remembered());
  let strokes = $state.raw<Stroke[]>([]);
  let begun = $state(0);
  let drawing = $state(false);
  let tool = $state<Tool>('pen');
  let ink = $state<Ink>('red');
  let field = $state<HTMLTextAreaElement>();

  function remembered(): string {
    try {
      return storage()?.getItem(NAME) ?? '';
    } catch {
      return '';
    }
  }

  const version = $derived<Version | undefined>(
    shown?.versions.find((one) => one.number === chosen) ?? shown?.versions.at(-1),
  );
  const playable = $derived(
    version !== undefined &&
      !blind.includes(version.number) &&
      canPlay(version, (type) => probe.canPlayType(type)),
  );
  const trouble = $derived(version ? troubleOf(version, playable, failed) : null);

  const threads = $derived(version ? threadsOf(comments, version.number) : []);
  /** Something is written: it stays on its picture while one looks around. */
  const writing = $derived(text.trim() !== '' || strokes.length > 0);
  const at = $derived(writing ? begun : frame);
  const pad = $derived(drawing && paused && at === frame ? { tool, ink } : null);
  const shownStrokes = $derived.by(() => {
    if (strokes.length > 0 && at === frame) return strokes;
    if (pad || !version) return [];
    return drawingAt(threads, opened, frame, version.rate, !paused)?.strokes ?? [];
  });

  $effect(() => {
    if (!writing) begun = frame;
  });

  // The video of this version: from the server, then straight from the depot.
  const addresses = $derived((shown?.direct ?? []).join(' '));
  const watched = $derived(trouble || !version ? 0 : version.number);
  $effect(() => {
    const one = shown?.versions.find((other) => other.number === watched);
    if (plain || addresses === '' || !one) return;
    const now = untrack(
      () =>
        new Route(
          one.size,
          rateOf(one),
          () =>
            new Direct(addresses.split(' '), (browser) => server.meet(view, one.number, browser)),
        ),
    );
    route = now;
    return () => {
      now.close();
      if (route === now) route = null;
    };
  });
  $effect(() => {
    if (plain) return;
    const container = navigator.serviceWorker;
    const answer = ({ data, ports: [port] }: MessageEvent<Asked>) => {
      if (port) feed(data, port, new URL(data.url).pathname === source ? route : null);
    };
    container.addEventListener('message', answer);
    const here = () => container.controller?.postMessage('here');
    const timer = window.setInterval(here, PRESENT);
    return () => {
      container.removeEventListener('message', answer);
      window.clearInterval(timer);
    };
  });
  const source = $derived(videoOf(view, watched));

  /** Straight from the server for good: this browser does not play it the other
      way. */
  function simplify() {
    plain = true;
    round += 1;
  }
  $effect(() => {
    if (plain || watched === 0) return;
    const timer = window.setTimeout(() => {
      if (!proven && document.visibilityState === 'visible') simplify();
    }, UNSEEN);
    return () => window.clearTimeout(timer);
  });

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
        await show(place.view, await server.look(place.view));
      } else {
        const opened = await server.open(place.token, secret);
        await show(opened.view, opened.shown);
      }
      refused = null;
      locked = false;
      await first();
    } catch (error) {
      refuse(error);
    }
    busy = false;
  }

  async function show(at: string, next: Shown) {
    const direct = (next.direct ?? []).length > 0 && (await held);
    // Not again for a page that already did without it.
    plain = !direct || (shown !== null && plain);
    if (!direct) void hold(navigator.serviceWorker, false);
    view = at;
    shown = next;
    document.title = next.title;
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

  async function read() {
    if (view === '' || document.visibilityState !== 'visible') return;
    try {
      comments = await server.comments(view);
      now = Date.now() / 1000;
    } catch {
      // What was read stays. `look` says when the link ended.
    }
  }

  function goTo(thread: Thread) {
    opened = thread.id;
    player?.pause();
    if (player) player.go(thread.frame);
    else frame = thread.frame;
  }

  async function attempt(action: () => Promise<unknown>): Promise<boolean> {
    problem = null;
    try {
      await action();
    } catch (error) {
      const code = error instanceof Refused ? error.code : 'network';
      problem = code === 'wait' ? 'slow' : code === 'review_comments_full' ? 'full' : 'send';
      if (code === 'review_gone' || code === 'review_closed') void look();
      return false;
    }
    await read();
    return true;
  }

  const say = (comment: Omit<NewComment, 'version' | 'name'>) =>
    attempt(async () => {
      if (!version) return;
      const own = shown?.team ? {} : { name: name.trim() };
      const id = await server.say(view, { version: version.number, ...own, ...comment });
      if (comment.parent === undefined) opened = id;
      try {
        if (own.name) storage()?.setItem(NAME, own.name);
      } catch {
        // Private browsing.
      }
    });

  async function send() {
    const drawn = strokes.length > 0 ? { drawing: { strokes } } : {};
    if (await say({ frame: at, text, ...drawn })) {
      forget();
    }
  }

  function forget() {
    text = '';
    strokes = [];
    drawing = false;
  }

  /** From a note in Resolve: straight to one comment. */
  async function first() {
    await read();
    const wanted = place?.kind === 'team' ? place.comment : undefined;
    const thread = comments.find((one) => one.id === wanted);
    if (!thread) return;
    chosen = thread.version;
    frame = thread.frame;
    opened = thread.id;
  }

  async function broken() {
    await look();
    const pause = PAUSES[tries];
    if (pause === undefined || version?.state !== 'ready') {
      failed = true;
      return;
    }
    if (!plain && (!proven || tries > 0)) {
      simplify();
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
  $effect(() => {
    const timer = window.setInterval(read, ANXIOUS);
    return () => window.clearInterval(timer);
  });
</script>

<svelte:document onvisibilitychange={() => (void look(), void read())} />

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
            opened = null;
            forget();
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
            source={plain ? videoOf(view, version.number, true) : source}
            {version}
            bind:frame
            bind:paused
            bind:this={player}
            {threads}
            strokes={shownStrokes}
            {pad}
            ondraw={(stroke) => (strokes = [...strokes, stroke])}
            onmark={goTo}
            oncomment={() => {
              player?.pause();
              field?.focus();
            }}
            onfailed={broken}
            onshown={() => {
              tries = 0;
              proven = true;
            }}
            onblind={() => (blind = [...blind, version.number])}
          />
        {/key}
      {/if}
    </main>
    <aside aria-label={t('review.comments')}>
      {#if problem}
        <p role="alert" class="refused">
          {t(
            problem === 'slow'
              ? 'review.slow'
              : problem === 'full'
                ? 'review.full_comments'
                : 'review.send_failed',
          )}
        </p>
      {/if}
      {#if !trouble}
        <Say
          {version}
          {frame}
          {at}
          team={shown.team}
          bind:text
          bind:name
          bind:strokes
          bind:drawing
          bind:tool
          bind:ink
          bind:field
          onstart={() => player?.pause()}
          onback={() => (player?.pause(), player?.go(at))}
          onsend={send}
        />
      {/if}
      <Comments
        {threads}
        {version}
        {now}
        team={shown.team}
        writable={version.state !== 'ended'}
        bind:open={opened}
        onopen={goTo}
        onanswer={(thread, answer) => say({ parent: thread.id, frame: thread.frame, text: answer })}
        ondone={async (thread) => {
          await attempt(() => server.done(view, thread.id, !thread.done));
        }}
        onremove={async (comment) => {
          await attempt(() => server.remove(view, comment.id));
        }}
      />
    </aside>
    <footer>
      {#if !trouble && mayBeSilent(version.sound)}<p class="muted">{t('review.silent')}</p>{/if}
      {#if !trouble}
        <details class="keys">
          <summary>{t('review.keys')}</summary>
          <dl>
            {#each ['space', 'arrows', 'shift', 'jkl', 'comment', 'others'] as const as key (key)}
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
    grid-template:
      'head head' auto
      'video said' minmax(0, 1fr)
      'keys said' auto / minmax(0, 1fr) 340px;
    height: 100dvh;
  }
  header {
    grid-area: head;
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
  aside {
    grid-area: said;
    min-height: 0;
    overflow-y: auto;
    border-left: 1px solid var(--line);
  }
  .refused {
    padding: 12px 14px 0;
  }
  main {
    grid-area: video;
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
    grid-area: keys;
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
  @media (max-width: 860px) {
    .page {
      grid-template:
        'head' auto
        'video' auto
        'said' auto
        'keys' auto / minmax(0, 1fr);
      height: auto;
    }
    aside {
      border-left: 0;
    }
  }
  @media (max-width: 700px) {
    /* Nobody types on a phone. */
    .keys {
      display: none;
    }
  }
</style>
