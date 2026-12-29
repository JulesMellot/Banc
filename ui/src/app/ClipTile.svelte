<!-- One clip among the others: its first image, its length, and what tells it
     from the next one. -->
<script lang="ts">
  import { clock, lengthOf, pictures, type Clip } from '../lib/find';
  import { t } from '../lib/i18n';
  import { decimal } from '../lib/i18n/current.svelte';
  import { shotLine, shotName } from '../lib/shots';
  import { clipAddress, frames, near } from './frames';

  let {
    project,
    clip,
    day,
    onOpen,
  }: {
    /** The folder of the project. */
    project: string;
    clip: Clip;
    /** Said while one searches: the days are mixed on the screen. */
    day: number | null;
    onOpen: () => void;
  } = $props();

  let seen = $state(false);
  let paper: HTMLCanvasElement;
  /** `null`: not known yet. */
  let drawn = $state<boolean | null>(null);

  const files = $derived(pictures(clip));
  const length = $derived(lengthOf(clip.facts));
  const line = $derived(shotLine(clip, decimal('.')));

  /** Draws the image of the first file that has one. */
  function draw([file, ...others]: string[]): () => void {
    if (file === undefined) {
      drawn = false;
      return () => undefined;
    }
    let stop = () => {};
    const given = frames.ask(clipAddress(project, file), (image) => {
      if (image === null) {
        stop = draw(others);
        return;
      }
      paper.width = image.width;
      paper.height = image.height;
      paper.getContext('2d')?.drawImage(image, 0, 0);
      drawn = true;
    });
    return () => {
      given();
      stop();
    };
  }

  const wanted = $derived(files.join('\n'));
  $effect(() => {
    if (!seen) return;
    const stop = draw(wanted === '' ? [] : wanted.split('\n'));
    return () => {
      stop();
      // The image of a clip that is far from the page takes no memory.
      paper.width = 0;
      drawn = null;
    };
  });
</script>

<button onclick={onOpen} data-path={clip.path} {@attach (node) => near(node, (is) => (seen = is))}>
  <span class={['picture', { drawn }]}>
    <canvas bind:this={paper} aria-hidden="true"></canvas>
    {#if drawn === false}
      <span class="why">
        {t(clip.here || clip.proxy_here ? 'shots.no_picture' : 'find.away')}
      </span>
    {/if}
    {#if length !== null}<em>{clock(length)}</em>{/if}
  </span>
  <span class="name">
    <b title={shotName(clip.path)}>{shotName(clip.path)}</b>
    {#if clip.good}
      <svg viewBox="0 0 16 16" role="img" aria-label={t('find.good')}>
        <path d="M3 8.5 6.5 12 13 4.5" />
      </svg>
    {/if}
  </span>
  <small title={line}>
    {day === null ? '' : `${t('today.day', { day })}${line ? ', ' : ''}`}{line}
  </small>
</button>

<style>
  button {
    display: block;
    width: 100%;
    min-width: 0;
    min-height: 0;
    padding: 0;
    font-weight: 400;
    text-align: left;
    background: none;
    border-radius: 5px;
  }
  button:hover:not(:disabled) {
    background: none;
  }
  .picture {
    position: relative;
    display: grid;
    place-items: center;
    aspect-ratio: 16 / 9;
    overflow: hidden;
    background: var(--raised);
    border-radius: 5px;
  }
  button:hover .picture {
    outline: 2px solid var(--fg);
  }
  canvas {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
    opacity: 0;
    transition: opacity 0.2s ease-out;
  }
  .drawn canvas {
    opacity: 1;
  }
  .why {
    padding: 0 10px;
    font-size: 12px;
    text-align: center;
    color: var(--muted);
  }
  em {
    position: absolute;
    right: 5px;
    bottom: 5px;
    padding: 1px 6px;
    font-size: 12px;
    font-style: normal;
    line-height: 16px;
    color: var(--ink-white);
    background: var(--ink-edge);
    border-radius: 3px;
  }
  .name {
    display: flex;
    gap: 6px;
    height: 20px;
    margin-top: 6px;
    line-height: 20px;
    white-space: nowrap;
  }
  .name b {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .name svg {
    flex: none;
    width: 14px;
    fill: none;
    stroke: var(--ok);
    stroke-width: 2.5;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  small {
    display: block;
    height: 20px;
    overflow: hidden;
    line-height: 20px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  @media (prefers-reduced-motion: reduce) {
    canvas {
      transition: none;
    }
  }
</style>
