<!--
  The video and its controls. A place is a frame, never a time: what is on the
  screen, the time code and what one goes to always agree.
-->
<script lang="ts">
  import { frameAt, timeCode, timeOf } from '../lib/frames';
  import { t } from '../lib/i18n';
  import { commandOf, faster, SPEEDS, type Command, type Version } from '../lib/player';

  let {
    source,
    version,
    frame = $bindable(0),
    onfailed,
    onshown,
    onblind,
  }: {
    source: string;
    version: Version;
    /** Kept when the video starts again. */
    frame: number;
    onfailed: () => void;
    /** Pictures arrive. */
    onshown: () => void;
    /** The browser has the file, and no picture. */
    onblind: () => void;
  } = $props();

  let stage = $state<HTMLElement>();
  let video = $state<HTMLVideoElement>();
  let bar = $state<HTMLElement>();
  let paused = $state(true);
  let waiting = $state(false);
  let speed = $state(1);
  let volume = $state(1);
  let muted = $state(false);
  let full = $state(false);
  let dragging = $state(false);
  /** Where to go once the browser is done with the last jump. */
  let wanted: number | null = null;

  const last = $derived(version.frames - 1);
  const part = $derived(last > 0 ? (frame / last) * 100 : 0);

  function go(to: number) {
    const target = Math.min(Math.max(Math.round(to), 0), last);
    frame = target;
    if (!video) return;
    if (video.seeking) {
      wanted = target;
    } else {
      video.currentTime = timeOf(target, version);
    }
  }

  function landed() {
    if (wanted !== null) {
      const target = wanted;
      wanted = null;
      go(target);
    } else if (video && video.paused) {
      // The controls of the system also move the video: full screen on an iPhone.
      const at = frameAt(video.currentTime, version);
      if (Math.abs(at - frame) > 1) frame = Math.min(at, last);
    }
  }

  async function play() {
    if (!video) return;
    if (frame >= last) go(0);
    try {
      await video.play();
    } catch {
      // Refused, or replaced by a pause: the button shows where it stands.
    }
  }

  function toggleFull() {
    if (document.fullscreenElement) {
      void document.exitFullscreen();
    } else if (stage?.requestFullscreen) {
      void stage.requestFullscreen().catch(() => undefined);
    } else {
      // An iPhone only gives the whole screen to the video itself.
      (video as { webkitEnterFullscreen?: () => void } | undefined)?.webkitEnterFullscreen?.();
    }
  }

  function run(command: Command) {
    const second = version.rate[0] / version.rate[1];
    switch (command.do) {
      case 'toggle':
        return paused ? void play() : video?.pause();
      case 'pause':
        return video?.pause();
      case 'play':
        speed = faster(!paused, speed);
        return void play();
      case 'step':
        video?.pause();
        return go(frame + command.frames);
      case 'jump':
        return go(frame + command.seconds * second);
      case 'start':
        return go(0);
      case 'end':
        return go(last);
      case 'mute':
        muted = !muted;
        return;
      case 'full':
        return toggleFull();
    }
  }

  function onkeydown(event: KeyboardEvent) {
    if ((event.target as Element | null)?.closest('input, textarea, select, summary')) return;
    const command = commandOf(event);
    if (command) {
      event.preventDefault();
      run(command);
    }
  }

  /** A click leaves the keyboard to the player. */
  const press = (command: Command) => (event: MouseEvent) => {
    if (event.detail > 0) (event.currentTarget as HTMLElement).blur();
    run(command);
  };

  function follow(event: PointerEvent) {
    if (!bar) return;
    const { left, width } = bar.getBoundingClientRect();
    go(((event.clientX - left) / width) * last);
  }

  /** The frame on the screen, while it plays. */
  $effect(() => {
    if (!video || paused) return;
    const playing = video;
    let next = 0;
    const read = (seconds: number) => {
      if (!dragging && !playing.seeking) frame = frameAt(seconds, version);
    };
    if ('requestVideoFrameCallback' in playing) {
      const shown = (_: number, { mediaTime }: { mediaTime: number }) => {
        read(mediaTime);
        next = playing.requestVideoFrameCallback(shown);
      };
      next = playing.requestVideoFrameCallback(shown);
      return () => playing.cancelVideoFrameCallback(next);
    }
    const look = () => {
      read((playing as HTMLVideoElement).currentTime);
      next = requestAnimationFrame(look);
    };
    next = requestAnimationFrame(look);
    return () => cancelAnimationFrame(next);
  });

  $effect(() => {
    if (video) video.playbackRate = speed;
  });

  function loaded() {
    if (!video) return;
    if (video.videoWidth === 0) {
      onblind();
      return;
    }
    video.playbackRate = speed;
    // Also shows the first picture where a browser waits for a click.
    video.currentTime = timeOf(frame, version);
  }
</script>

<svelte:window {onkeydown} />
<svelte:document onfullscreenchange={() => (full = document.fullscreenElement !== null)} />

<section class="player" class:full bind:this={stage} aria-label={t('review.player')}>
  <div class="picture">
    <!-- svelte-ignore a11y_media_has_caption -->
    <video
      bind:this={video}
      bind:paused
      bind:volume
      bind:muted
      src={source}
      preload="metadata"
      playsinline
      width={version.width}
      height={version.height}
      onclick={() => run({ do: 'toggle' })}
      onloadedmetadata={loaded}
      onseeked={landed}
      onwaiting={() => (waiting = true)}
      onplaying={() => (waiting = false)}
      oncanplay={() => (waiting = false)}
      onloadeddata={onshown}
      onended={() => (frame = last)}
      onerror={onfailed}
    ></video>
  </div>

  <div class="controls">
    <div
      class="bar"
      role="slider"
      tabindex="0"
      aria-label={t('review.position')}
      aria-valuemin="0"
      aria-valuemax={last}
      aria-valuenow={frame}
      aria-valuetext={timeCode(frame, version)}
      bind:this={bar}
      onpointerdown={(event) => {
        dragging = true;
        event.currentTarget.setPointerCapture(event.pointerId);
        follow(event);
      }}
      onpointermove={(event) => dragging && follow(event)}
      onpointerup={() => (dragging = false)}
      onpointercancel={() => (dragging = false)}
    >
      <div class="track"><div class="done" style:width="{part}%"></div></div>
      <div class="head" style:left="{part}%"></div>
    </div>

    <div class="line">
      <div class="group">
        <button
          class="icon"
          onclick={press({ do: 'step', frames: -1 })}
          aria-label={t('review.back')}
          title={t('review.back')}
        >
          <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M5 4h2v12H5zM16 4v12L8 10z" /></svg>
        </button>
        <button
          class="icon play"
          onclick={press({ do: 'toggle' })}
          aria-label={t(paused ? 'review.play' : 'review.pause')}
          title={t(paused ? 'review.play' : 'review.pause')}
        >
          <svg viewBox="0 0 20 20" aria-hidden="true">
            <path d={paused ? 'M5 3l12 7-12 7z' : 'M5 3h4v14H5zM11 3h4v14h-4z'} />
          </svg>
        </button>
        <button
          class="icon"
          onclick={press({ do: 'step', frames: 1 })}
          aria-label={t('review.forward')}
          title={t('review.forward')}
        >
          <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M13 4h2v12h-2zM4 4l8 6-8 6z" /></svg>
        </button>
      </div>
      <p class="time" class:waiting={waiting && !paused}>
        <strong>{timeCode(frame, version)}</strong>
        <span class="muted">{timeCode(last, version)}</span>
      </p>
      <div class="group end">
        <select bind:value={speed} aria-label={t('review.speed')} title={t('review.speed')}>
          {#each SPEEDS as one (one)}
            <option value={one}>{String(one).replace('.', ',')}×</option>
          {/each}
        </select>
        <button
          class="icon"
          onclick={press({ do: 'mute' })}
          aria-label={t(muted ? 'review.unmute' : 'review.mute')}
          title={t(muted ? 'review.unmute' : 'review.mute')}
        >
          <svg viewBox="0 0 20 20" aria-hidden="true">
            <path d="M3 7h3l5-4v14l-5-4H3z" />
            <path
              class="stroke"
              d={muted ? 'M14 8l4 4M18 8l-4 4' : 'M14 7a4 4 0 0 1 0 6M16 4.500a8 8 0 0 1 0 11'}
            />
          </svg>
        </button>
        <input
          class="volume"
          type="range"
          min="0"
          max="1"
          step="0.05"
          bind:value={volume}
          oninput={() => (muted = false)}
          aria-label={t('review.volume')}
        />
        <button
          class="icon"
          onclick={press({ do: 'full' })}
          aria-label={t(full ? 'review.full_leave' : 'review.full')}
          title={t(full ? 'review.full_leave' : 'review.full')}
        >
          <svg viewBox="0 0 20 20" aria-hidden="true">
            <path class="stroke" d="M3 7V3h4M13 3h4v4M17 13v4h-4M7 17H3v-4" />
          </svg>
        </button>
      </div>
    </div>
  </div>
</section>

<style>
  .player {
    display: grid;
    grid-template-rows: minmax(0, 1fr) auto;
    min-width: 0;
    min-height: 0;
    height: 100%;
    background: var(--side);
  }
  .picture {
    display: grid;
    place-items: center;
    min-height: 0;
    overflow: hidden;
  }
  video {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .controls {
    padding: 0 14px 10px;
    background: var(--bg);
  }
  .bar {
    position: relative;
    height: 32px;
    cursor: pointer;
    touch-action: none;
  }
  .track {
    position: absolute;
    inset: 14px 0 auto;
    height: 4px;
    background: var(--line);
    border-radius: 2px;
    overflow: hidden;
  }
  .done {
    height: 100%;
    background: var(--muted);
  }
  /* The playhead of a timeline. */
  .head {
    position: absolute;
    top: 6px;
    width: 2px;
    height: 20px;
    margin-left: -1px;
    background: var(--fg);
  }
  .line {
    display: grid;
    grid-template-columns: 1fr auto 1fr;
    gap: 6px 16px;
    align-items: center;
  }
  .group {
    display: flex;
    gap: 4px;
    align-items: center;
  }
  .end {
    justify-content: flex-end;
    gap: 8px;
  }
  .time {
    display: flex;
    gap: 10px;
    white-space: nowrap;
  }
  .waiting strong {
    color: var(--muted);
  }
  .icon {
    width: 36px;
    min-height: 36px;
    padding: 0;
    background: none;
  }
  .play {
    width: 44px;
  }
  svg {
    width: 20px;
    height: 20px;
    fill: currentColor;
  }
  .stroke {
    fill: none;
    stroke: currentColor;
    stroke-width: 1.8;
  }
  .end select {
    width: auto;
    min-height: 34px;
    padding-block: 4px;
  }
  .player input.volume {
    width: 84px;
    min-height: 24px;
    padding: 0;
    accent-color: var(--fg);
    border: 0;
  }
  @media (max-width: 700px) {
    .line {
      grid-template-columns: 1fr auto;
    }
    .time {
      grid-row: 1;
      grid-column: 1 / -1;
      justify-content: space-between;
    }
    /* A phone has its own buttons for it. */
    .player input.volume {
      display: none;
    }
    .icon {
      width: 44px;
      min-height: 44px;
    }
  }
</style>
