<!-- The first launch: from the opening to the window, in one drawing that never
     cuts. It asks for nothing more than `Join`, which stays for a workstation
     that was already in a team. -->
<script lang="ts" module>
  type Shown = 'opening' | 'welcome' | 'invitation' | 'name' | 'joining' | 'joined' | 'card';
</script>

<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';

  import type { Commands } from '../lib/agent';
  import { t } from '../lib/i18n';
  import { isLink, type Joined, type JoinStep } from '../lib/join';
  import { joinSteps } from '../lib/stage';
  import Fold from './Fold.svelte';
  import { Joining } from './joining.svelte';
  import { Painter } from './painter';
  import WelcomeCard from './WelcomeCard.svelte';

  /** The steps of joining stay long enough to be read. */
  const JOINING_MS = 1600;

  let {
    banc,
    missing,
    link,
    arrived,
    opened,
    trial,
    busy = $bindable(),
    onLink,
    onJoined,
    onRefresh,
    onOpened,
    onAdminKey,
    onEnter,
    onQuit,
  }: {
    banc: Commands;
    /** The service is not installed. */
    missing: boolean;
    link: string | null;
    /** The name of this workstation once it is in the team. */
    arrived: string | null;
    /** The opening was already played. */
    opened: boolean;
    /** This workstation has projects, so cards too. */
    trial: boolean;
    busy: boolean;
    onLink: (link: string | null) => void;
    onJoined: (end: Joined) => void;
    onRefresh?: () => void;
    onOpened?: () => void;
    /** Absent from a demonstration: the key is a real one. */
    onAdminKey?: () => void;
    onEnter: () => void;
    /** Only a demonstration can be left at any moment, and it says what it is. */
    onQuit?: () => void;
  } = $props();

  const joining = new Joining({
    get banc() {
      return banc;
    },
    get link() {
      return link;
    },
    get busy() {
      return busy;
    },
    set busy(now) {
      busy = now;
    },
    onLink: (next) => onLink(next),
    onJoined: (end) => onJoined(end),
    onRefresh: () => onRefresh?.(),
  });

  let canvas: HTMLCanvasElement;
  let root: HTMLElement;
  let painter = $state<Painter>();
  let scene = $state<Shown>('opening');
  let leaving = $state(false);
  let seen = $state<JoinStep[]>([]);
  /** The service was missing when joining began. */
  let installs = $state(false);
  let since = 0;

  const steps = $derived(joinSteps(installs, seen, arrived !== null));

  function go(next: Shown) {
    if (next === scene) return;
    scene = next;
    if (next !== 'opening') {
      onOpened?.();
      painter?.show(next);
    }
    // Whoever does not see the drawing is told where they are.
    void tick().then(() => {
      const first = root.querySelector<HTMLElement>(next === 'name' ? 'input' : 'h1');
      first?.focus({ preventScroll: true });
      if (first instanceof HTMLInputElement) first.select();
    });
  }

  onMount(() => {
    const calm = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    const made = new Painter(canvas, calm);
    const watch = new ResizeObserver(([entry]) => {
      const { width, height } = entry!.contentRect;
      made.resize({ w: width, h: height });
    });
    made.resize({ w: root.clientWidth, h: root.clientHeight });
    watch.observe(root);
    painter = made;
    if (opened) {
      go('invitation');
    } else if (calm) {
      go('welcome');
    } else {
      made.open(() => go('welcome'));
    }
    return () => {
      watch.disconnect();
      made.stop();
    };
  });

  // The invitation was read, or can no longer serve.
  $effect(() => {
    const read = joining.summary !== null;
    untrack(() => {
      if (scene === 'invitation' && read) go('name');
    });
  });
  $effect(() => {
    if (link === null && arrived === null) {
      untrack(() => {
        if (scene === 'name' || scene === 'joining') go('invitation');
      });
    }
  });
  const start = () => go(joining.summary ? 'name' : 'invitation');

  function useCopied(event: MouseEvent) {
    const { x, y, width: w, height: h } = (event.currentTarget as Element).getBoundingClientRect();
    void joining.useCopied().then(() => {
      if (link !== null) painter?.startFrom({ x, y, w, h });
    });
  }

  function join(event: SubmitEvent) {
    seen = [];
    installs = missing;
    since = Date.now();
    go('joining');
    joining.join(event);
  }
  $effect(() => {
    const { step } = joining;
    if (step !== null && untrack(() => seen).at(-1) !== step) {
      seen = [...untrack(() => seen), step];
    }
  });
  $effect(() => {
    // Each step that is done lights its part of the timeline.
    const done = steps.filter(({ state }) => state === 'done').length;
    if (scene === 'joining') painter?.light(Math.floor((3 * done) / steps.length));
  });
  $effect(() => {
    if (joining.error) {
      untrack(() => {
        if (scene === 'joining' && link !== null) go('name');
      });
    }
  });
  $effect(() => {
    if (arrived === null) return;
    const timer = setTimeout(
      () => go('joined'),
      Math.max(0, JOINING_MS - (Date.now() - untrack(() => since))),
    );
    return () => clearTimeout(timer);
  });

  $effect(() => {
    if (painter && scene !== 'card') {
      painter.label =
        scene === 'name' || scene === 'joining' ? joining.name || t('window.station') : '';
      painter.wake();
    }
  });

  /** The window is ready under this one: the clips take their place in it. */
  function enter() {
    const rows = [...document.querySelectorAll('.window nav, .window main .rows > *')].map(
      (row) => {
        const { x, y, width: w, height: h } = row.getBoundingClientRect();
        return { x, y, w, h };
      },
    );
    const { clientHeight } = root;
    leaving = true;
    painter?.leave(
      rows.filter((row) => row.w > 0 && row.y < clientHeight),
      onEnter,
    );
  }

  const point = (event: PointerEvent) => [event.offsetX, event.offsetY] as const;
</script>

<main class={['welcome', { leaving, joined: scene === 'joined' }]} bind:this={root}>
  <canvas
    bind:this={canvas}
    aria-hidden="true"
    onpointerdown={(event) => {
      if (painter?.down(...point(event))) canvas.setPointerCapture(event.pointerId);
    }}
    onpointermove={(event) => painter?.move(...point(event))}
    onpointerup={() => painter?.up()}
    onpointercancel={() => painter?.up()}
  ></canvas>

  {#if onQuit && !leaving}
    <p class="corner demo">
      <span>{t('replay.said')}</span>
      <button onclick={onQuit}>{t('welcome.skip')}</button>
    </p>
  {/if}
  {#if scene === 'opening'}
    {#if !onQuit}
      <button class="corner" onclick={() => go('welcome')}>{t('welcome.skip')}</button>
    {/if}
  {:else if !leaving}
    {#key scene}
      <div class={['scene', { late: scene === 'joined' || scene === 'card' }]}>
        {#if scene === 'welcome'}
          <h1 class="large" tabindex="-1">{t('welcome.title')}</h1>
          <p>{t('welcome.text')}</p>
          <div class="actions">
            <button class="primary" onclick={start}>{t('welcome.start')}</button>
            {#if onAdminKey}
              <button class="link" onclick={onAdminKey}>{t('adminkey.title')}</button>
            {/if}
          </div>
        {:else if scene === 'invitation'}
          <h1 tabindex="-1">{t('welcome.invitation')}</h1>
          <p>{t('welcome.invitation_text')}</p>
          <p>{t('join.paste_allowed')}</p>
          {#if joining.none}<p class="warn" role="status">{t('join.none')}</p>{/if}
          {#if joining.error}<p role="alert">{joining.error}</p>{/if}
          <div class="actions">
            <button class="primary" onclick={useCopied} disabled={busy} aria-busy={busy}>
              {t('join.copied')}
            </button>
          </div>
          <button
            class="link"
            onclick={() => (joining.byHand = !joining.byHand)}
            aria-expanded={joining.byHand}
          >
            {t('join.by_hand')}
          </button>
          {#if joining.byHand}
            <form onsubmit={joining.usePasted}>
              <label>
                {t('join.first')}
                <input bind:value={joining.first} required autocomplete="off" spellcheck="false" />
              </label>
              {#if !isLink(joining.first)}
                <label>
                  {t('invites.key')}
                  <input bind:value={joining.key} required autocomplete="off" spellcheck="false" />
                </label>
              {/if}
              <div><button type="submit" disabled={busy}>{t('join.continue')}</button></div>
            </form>
          {/if}
          {#if onAdminKey}
            <button class="link" onclick={onAdminKey}>{t('adminkey.title')}</button>
          {/if}
          {#if missing && !busy && !onQuit}
            <div class="repair">
              <Fold title={t('join.repair')}>
                <div class="stack">
                  <p>{t('join.repair_help')}</p>
                  <button onclick={joining.repair}>{t('join.repair_submit')}</button>
                </div>
              </Fold>
            </div>
          {/if}
        {:else if scene === 'name'}
          <h1 tabindex="-1">{t('welcome.name')}</h1>
          <form onsubmit={join}>
            <label>
              {t('join.name')}
              <input
                bind:value={joining.name}
                required
                maxlength="64"
                autocomplete="off"
                spellcheck="false"
                aria-describedby="name-hint"
              />
              <small id="name-hint">{t('join.name_hint')}</small>
            </label>
            {#if joining.summary}
              <div>
                <p>{t('join.from_link', { server: joining.summary.server })}</p>
                <small>
                  {t('join.fingerprint', { fingerprint: joining.summary.fingerprint })}
                </small>
              </div>
            {/if}
            {#if joining.error}<p role="alert">{joining.error}</p>{/if}
            <div class="actions">
              <button type="submit" class="primary" disabled={busy || !joining.summary}>
                {#if joining.error}
                  {t('common.retry')}
                {:else}
                  {t(missing ? 'join.install_submit' : 'join.submit')}
                {/if}
              </button>
              <button type="button" class="link" onclick={() => onLink(null)}>
                {t('join.other')}
              </button>
            </div>
            {#if missing}<p>{t('join.install_help')}</p>{/if}
          </form>
        {:else if scene === 'joining'}
          <h1 tabindex="-1">{t('welcome.joining')}</h1>
          <ul class="plain steps" aria-live="polite">
            {#each steps as { step, state } (step)}
              <li class={state} aria-current={state === 'now' ? 'step' : undefined}>
                {t(`welcome.step.${step}`)}
                {#if state === 'done'}
                  <span class="ok" role="img" aria-label={t('welcome.step_done')}>✓</span>
                {/if}
              </li>
            {/each}
          </ul>
        {:else if scene === 'joined'}
          <h1 class="huge" tabindex="-1">{t('welcome.joined', { name: arrived ?? '' })}</h1>
          <p>{t('welcome.joined_text')}</p>
          <div class="actions">
            <button class="primary" onclick={() => (trial ? go('card') : enter())}>
              {t('join.continue')}
            </button>
          </div>
        {:else if scene === 'card' && painter}
          <WelcomeCard {painter} onEnter={enter} />
        {/if}
      </div>
    {/key}
  {/if}
</main>

<style>
  .welcome {
    position: fixed;
    inset: 0;
    z-index: 10;
    overflow: hidden;
    background: var(--side);
  }
  /* The real window appears under the clips that fall into place. */
  .leaving {
    pointer-events: none;
    background: transparent;
    transition: background-color 0.5s 0.5s;
  }
  canvas {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    touch-action: none;
  }
  .corner {
    position: absolute;
    top: 18px;
    right: 18px;
  }
  /* Readable on the clips of the opening, and on the one that fills the window. */
  .demo {
    z-index: 1;
    display: flex;
    gap: 12px;
    align-items: center;
    padding: 4px 4px 4px 12px;
    font-size: 13px;
    background: var(--side);
    border-radius: var(--radius);
  }
  .scene {
    position: absolute;
    inset: 0 auto 0 0;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    width: 48.5%;
    padding: clamp(20px, 8vh, 56px) 20px clamp(24px, 8vh, 56px) clamp(24px, 5.6vw, 84px);
    overflow-y: auto;
    font-size: 15px;
  }
  /* At the bottom, and still reached by scrolling when it is too tall. */
  .scene > :global(:first-child) {
    margin-top: auto;
  }
  .scene :global(> *) {
    flex: none;
    max-width: 100%;
    animation: rise 0.7s 0.25s cubic-bezier(0.16, 1, 0.3, 1) both;
  }
  .scene :global(> :nth-child(2)) {
    animation-delay: 0.36s;
  }
  .scene :global(> :nth-child(n + 3)) {
    animation-delay: 0.47s;
  }
  /* Once the clip that covers the window is there, or gone. */
  .late :global(> *) {
    animation-delay: 0.65s;
  }
  .late :global(> :nth-child(n + 2)) {
    animation-delay: 0.8s;
  }
  @keyframes rise {
    from {
      opacity: 0;
      transform: translateY(20px);
    }
  }
  .scene :global(h1) {
    font-size: clamp(27px, min(4.6vw, 8vh), 64px);
    font-weight: 680;
    font-stretch: 118%;
    letter-spacing: -0.025em;
    line-height: 1.03;
    text-wrap: balance;
    outline: none;
  }
  .scene :global(h1.large) {
    font-size: clamp(32px, min(5.9vw, 11vh), 88px);
  }
  .scene :global(h1.answer) {
    font-size: clamp(25px, min(3.8vw, 7vh), 52px);
  }
  .scene :global(h1.huge) {
    font-size: clamp(38px, min(8.4vw, 15vh), 128px);
  }
  .scene :global(p) {
    margin-top: 14px;
  }
  .scene :global(p:not(.warn, [role='alert'])) {
    color: var(--muted);
  }
  .scene :global(.actions) {
    margin-top: 22px;
  }
  .scene :global(.primary) {
    min-height: 46px;
    padding: 11px 20px;
    font-size: 15px;
  }
  .scene > .link {
    margin-top: 12px;
  }
  form {
    width: 100%;
    margin-top: 20px;
  }
  form p {
    margin-top: 0;
  }
  form .actions {
    margin-top: 6px;
  }
  .repair {
    width: 100%;
    margin-top: 16px;
  }
  .steps {
    margin-top: 20px;
    font-size: 18px;
    font-weight: 600;
  }
  .steps li {
    padding: 4px 0;
    color: var(--muted);
  }
  .steps .now {
    color: var(--fg);
  }
  /* On the clip that covers the whole window. */
  .joined .scene {
    width: 100%;
    color: var(--on-accent);
  }
  .joined .scene p {
    font-size: 18px;
    color: var(--on-accent);
  }
  .joined .primary,
  .joined .primary:hover:not(:disabled) {
    color: var(--fg);
    background: var(--on-accent);
  }
  .joined .primary:focus-visible {
    outline-color: var(--on-accent);
  }
  /* The smallest window still shows the button. */
  @media (max-height: 560px) {
    /* Above the card, never on it. */
    .demo {
      top: 5px;
      padding-block: 2px;
    }
    .demo button {
      min-height: 30px;
      padding-block: 3px;
    }
    form {
      gap: 10px;
      margin-top: 14px;
    }
    form .actions {
      margin-top: 2px;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .scene :global(> *) {
      animation: none;
    }
    .leaving {
      transition: none;
    }
  }
</style>
