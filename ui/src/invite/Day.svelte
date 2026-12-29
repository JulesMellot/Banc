<!-- One day of a team as an edit suite: the window of a workstation as the
     viewer, and under it a timeline with one track per machine. The playhead is
     a slider. The texts under it say all that the drawing shows. -->
<script lang="ts">
  import { onMount, type Snippet } from 'svelte';

  import {
    CLIPS,
    clockAt,
    LANES,
    LENGTH,
    lineAt,
    momentAt,
    MOMENTS,
    progress,
    startOf,
    subjectOf,
    toneOf,
    travelled,
    TRAVELS,
    type Lane,
    type Moment,
  } from '../lib/day';
  import type { HomeText } from '../lib/i18n/home';
  import Screen from './Screen.svelte';

  let { t, children }: { t: HomeText; children: Snippet } = $props();

  /** The day lasts about twenty seconds. */
  const PER_SECOND = 20;
  /** A moment that still says something when nothing moves. */
  const STILL = 256;

  const still = window.matchMedia('(prefers-reduced-motion: reduce)');
  const small = window.matchMedia('(max-width: 860px)');

  let position = $state(STILL);
  /** Where the playhead is going, or nowhere. */
  let until = $state<number | null>(null);
  let texts = $state<HTMLElement[]>([]);

  const moment = $derived(momentAt(position));
  const line = $derived(lineAt(position));
  const time = $derived(t('site.clock', clockAt(position)));
  const share = (value: number) => `${(100 * value) / LENGTH}%`;
  const row = (lane: Lane) => LANES.indexOf(lane);

  function goTo(to: number) {
    if (still.matches) {
      position = to;
      until = null;
    } else {
      until = to;
    }
  }

  function show(one: Moment) {
    position = startOf(one);
    goTo(startOf(one) + 99);
  }

  function toggle() {
    if (until !== null) {
      until = null;
      return;
    }
    if (position >= LENGTH - 1) position = 0;
    until = LENGTH;
  }

  const moving = $derived(until !== null);
  $effect(() => {
    if (!moving) return;
    let last = performance.now();
    let frame = requestAnimationFrame(function step(now) {
      // A tab that comes back does not jump.
      const passed = Math.min(now - last, 100) / 1000;
      last = now;
      if (until === null) return;
      position = Math.min(until, position + passed * PER_SECOND);
      if (position >= until) until = null;
      else frame = requestAnimationFrame(step);
    });
    return () => cancelAnimationFrame(frame);
  });

  onMount(() => {
    if (!small.matches) {
      if (!still.matches) {
        position = 0;
        until = LENGTH;
      }
      return;
    }
    // On a phone the timeline stays in sight, and reading moves the playhead.
    const seen = new IntersectionObserver(
      (entries) => {
        const entry = entries.find((one) => one.isIntersecting);
        const read = MOMENTS[texts.indexOf(entry?.target as HTMLElement)];
        if (read) show(read);
      },
      { rootMargin: '-40% 0px -34% 0px' },
    );
    texts.forEach((text) => seen.observe(text));
    return () => seen.disconnect();
  });
</script>

<div class="suite">
  <div class="intro">{@render children()}</div>

  <Screen {t} {position} />

  <h2>{t('site.day')}</h2>
  <p class="muted note">{t('site.day_note')}</p>

  <div class="timeline" style:--position={position / LENGTH}>
    <div class="transport">
      <button aria-label={t(moving ? 'site.pause' : 'site.play')} onclick={toggle}>
        <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
          {#if moving}
            <path d="M4 3h3v10H4zM9 3h3v10H9z" />
          {:else}
            <path d="M4 2.5v11l9.5-5.5z" />
          {/if}
        </svg>
      </button>
      <span aria-hidden="true">{time}</span>
    </div>
    <div class="ruler">
      <input
        type="range"
        min="0"
        max={LENGTH}
        step="1"
        value={position}
        aria-label={t('site.scrub')}
        aria-valuetext={t('site.scrub_value', { time, moment: t(`site.moment.${moment}`) })}
        oninput={(event) => {
          until = null;
          position = event.currentTarget.valueAsNumber;
        }}
      />
    </div>
    <div class="heads" aria-hidden="true">
      {#each LANES as lane (lane)}
        <div>
          <strong>{t(`site.lane.${lane}`)}</strong>
          <span>{t(`site.where.${lane}`)}</span>
        </div>
      {/each}
    </div>
    <div class="view" aria-hidden="true">
      <div class="lanes">
        {#each MOMENTS as one (one)}
          <i class="mark" style:left={share(startOf(one))}></i>
        {/each}
        {#each TRAVELS as travel, index (index)}
          {@const done = travelled(position, travel)}
          <div
            class="travel"
            class:gone={done > 0}
            class:up={row(travel.to) < row(travel.from)}
            style:left={share(travel.at)}
            style:--from={Math.min(row(travel.from), row(travel.to))}
            style:--rows={Math.abs(row(travel.to) - row(travel.from))}
            style:--done={done}
          >
            <i class:moving={done > 0 && done < 1}></i>
          </div>
        {/each}
        {#each CLIPS as clip, index (index)}
          <div
            class="clip {clip.name}"
            style:left={share(clip.from)}
            style:width={share(clip.to - clip.from)}
            style:--row={row(clip.lane)}
          >
            <div><i style:--here={progress(position, clip.from, clip.to)}></i></div>
            <span class:here={position >= clip.from}>{t(`site.clip.${clip.name}`)}</span>
          </div>
        {/each}
        <i class="playhead"></i>
      </div>
    </div>
    <p class="said" aria-hidden="true">
      <strong>{t(`site.window.${subjectOf(line)}`)}</strong>
      <span class={toneOf(line)}>{t(`site.window.line.${line}`)}</span>
    </p>
  </div>

  <ol>
    {#each MOMENTS as one, index (one)}
      <li class:now={moment === one}>
        <small bind:this={texts[index]}>{t('site.clock', clockAt(startOf(one)))}</small>
        <button
          class="link"
          aria-current={moment === one ? 'step' : undefined}
          onclick={() => show(one)}
        >
          {t(`site.moment.${one}`)}
        </button>
        <p>{t(`site.moment.${one}.text`)}</p>
      </li>
    {/each}
  </ol>
</div>

<style>
  .suite {
    --heads: 132px;
    --row-height: 50px;
    --bar: 22px;
    display: grid;
    grid-template-columns: minmax(0, 1.12fr) minmax(0, 1fr);
    gap: 0 clamp(28px, 4vw, 56px);
  }
  .suite > :global(*) {
    grid-column: 1 / -1;
  }
  .suite > .intro {
    grid-column: 1;
    display: grid;
    align-content: center;
    gap: 22px;
    padding-block: 20px;
  }
  .suite > :global(.screen) {
    grid-column: 2;
  }
  h2 {
    margin-top: 40px;
    font-size: 17px;
    font-stretch: 110%;
  }
  .note {
    margin: 2px 0 12px;
    font-size: 13px;
  }

  .timeline {
    display: grid;
    grid-template-columns: var(--heads) minmax(0, 1fr);
  }
  .transport {
    display: flex;
    align-items: center;
    gap: 10px;
    font-weight: 600;
  }
  .transport button {
    width: 36px;
    min-height: 36px;
    padding: 0;
  }
  svg {
    fill: currentColor;
  }

  /* The slider is the ruler. Its thumb is the top of the playhead. */
  .ruler {
    --thumb: 14px;
    display: flex;
    align-items: flex-end;
    height: 44px;
    border-bottom: 1px solid var(--line);
  }
  .timeline .ruler input[type='range'] {
    flex: none;
    width: calc(100% + var(--thumb));
    height: 44px;
    min-height: 0;
    margin: 0 calc(var(--thumb) / -2);
    padding: 0;
    appearance: none;
    background: none;
    border: 0;
    cursor: ew-resize;
    touch-action: pan-y;
  }
  /* The ring goes around the thumb, not around the whole day. */
  .ruler input[type='range']:focus-visible {
    outline: none;
  }
  .ruler input[type='range']:focus-visible::-webkit-slider-thumb {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .ruler input[type='range']:focus-visible::-moz-range-thumb {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .ruler input[type='range']::-webkit-slider-runnable-track {
    height: 44px;
  }
  .ruler input[type='range']::-moz-range-track {
    height: 44px;
  }
  .ruler input[type='range']::-webkit-slider-thumb {
    width: var(--thumb);
    height: 20px;
    margin-top: 24px;
    appearance: none;
    background: var(--fg);
    border: 0;
    border-radius: 3px 3px 7px 7px;
  }
  .ruler input[type='range']::-moz-range-thumb {
    width: var(--thumb);
    height: 20px;
    background: var(--fg);
    border: 0;
    border-radius: 3px 3px 7px 7px;
    transform: translateY(12px);
  }

  .heads > div {
    display: grid;
    align-content: start;
    height: var(--row-height);
    padding-top: 8px;
    line-height: 1.25;
    border-bottom: 1px solid var(--line);
  }
  .heads span {
    font-size: 12px;
    color: var(--muted);
  }
  .view {
    min-width: 0;
  }
  .lanes {
    position: relative;
    height: calc(var(--row-height) * 4);
    background: repeating-linear-gradient(
      transparent 0 calc(var(--row-height) - 1px),
      var(--line) calc(var(--row-height) - 1px) var(--row-height)
    );
  }
  .mark {
    position: absolute;
    top: -12px;
    bottom: 0;
    width: 1px;
    background: var(--line);
  }

  .clip {
    --color: var(--clip-b);
    position: absolute;
    top: calc(var(--row) * var(--row-height) + 7px);
    padding-right: 2px;
    font-size: 12px;
    line-height: 16px;
    color: var(--muted);
    white-space: nowrap;
  }
  /* The lines pass behind the words. */
  .clip span {
    position: relative;
    z-index: 1;
    display: inline-block;
    padding-right: 4px;
    background: var(--bg);
  }
  .clip.card,
  .clip.proxies,
  .clip.rushes {
    --color: var(--clip-a);
  }
  .clip.grade {
    --color: var(--edge);
  }
  .clip > div {
    height: var(--bar);
    overflow: hidden;
    background: var(--bg);
    border: 1px solid var(--color);
    border-radius: 3px;
  }
  .clip i {
    display: block;
    height: 100%;
    background: var(--color);
    transform: scaleX(var(--here));
    transform-origin: left;
  }
  .here {
    color: var(--fg);
  }

  .travel {
    position: absolute;
    top: calc(var(--from) * var(--row-height) + 18px);
    width: 1px;
    height: calc(var(--rows) * var(--row-height));
    background: var(--fg);
    opacity: 0;
  }
  /* Where it leaves from. */
  .travel::before {
    content: '';
    position: absolute;
    top: -3px;
    left: -3px;
    width: 7px;
    height: 7px;
    background: var(--fg);
    border-radius: 50%;
  }
  .travel.up::before {
    top: auto;
    bottom: -3px;
  }
  .travel.gone {
    opacity: 1;
  }
  .travel i {
    display: none;
    position: absolute;
    top: -5px;
    left: -8px;
    width: 17px;
    height: 10px;
    background: var(--fg);
    border-radius: 2px;
    transform: translateY(calc(var(--done) * var(--rows) * var(--row-height)));
  }
  .travel.up i {
    transform: translateY(calc((1 - var(--done)) * var(--rows) * var(--row-height)));
  }
  .travel i.moving {
    display: block;
    z-index: 1;
  }
  .playhead {
    position: absolute;
    top: 0;
    bottom: 0;
    left: calc(var(--position) * 100% - 1px);
    width: 2px;
    background: var(--fg);
  }

  ol {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    margin: 0;
    padding: 0 0 0 var(--heads);
    list-style: none;
  }
  li {
    display: grid;
    align-content: start;
    gap: 4px;
    padding: 14px 20px 0 0;
    color: var(--muted);
    font-size: 14px;
  }
  li.now {
    color: var(--fg);
  }
  li button.link {
    justify-self: start;
    font-size: 15px;
    color: inherit;
    text-decoration-color: transparent;
  }
  li button.link:hover,
  li.now button.link {
    color: var(--fg);
    text-decoration-color: var(--muted);
  }
  .said {
    display: none;
  }

  @media (max-width: 860px) {
    .suite {
      grid-template-columns: minmax(0, 1fr);
      --row-height: 56px;
    }
    .suite > :global(.screen) {
      grid-column: 1;
      margin-top: 12px;
    }
    .timeline {
      position: sticky;
      top: 0;
      z-index: 1;
      grid-template-columns: 96px minmax(0, 1fr);
      padding-bottom: 8px;
      background: var(--bg);
    }
    .transport {
      gap: 6px;
      font-size: 13px;
    }
    .transport button {
      width: 32px;
    }
    .said {
      display: flex;
      flex-wrap: wrap;
      grid-column: 1 / -1;
      justify-content: space-between;
      gap: 0 12px;
      align-content: start;
      /* Two lines, so that what is read does not move. */
      min-height: 52px;
      padding-top: 8px;
    }
    .heads {
      z-index: 1;
      grid-area: 2 / 1;
      background: var(--bg);
    }
    .view {
      overflow: hidden;
    }
    /* The track runs under the window, as in an editing program. */
    .lanes {
      width: 820px;
      transform: translateX(calc(var(--position) * (100vw - 132px - 820px)));
    }
    ol {
      grid-template-columns: minmax(0, 1fr);
      padding: 0;
    }
    li {
      min-height: 30vh;
      padding: 20px 0 0;
      font-size: 16px;
    }
    li button.link {
      font-size: 19px;
    }
  }
</style>
